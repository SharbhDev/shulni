#![forbid(unsafe_code)]
//! Pure-Rust event-driven WASM Shulni compiler studio wrapping `srx-sn`.

pub mod boot;

#[cfg(feature = "studio-rust")]
pub use studio::{CompilerStudio, MAX_INPUT_BYTES};

#[cfg(feature = "studio-rust")]
mod studio {
    use srx_sn::frontend::FixKind;
    use srx_sn::inspect::{self, RepairItem, TextEdit};
    use srx_sn::{c11, cas, check_source};

    pub const MAX_INPUT_BYTES: usize = 16_384;

    fn has_disallowed_source_char(src: &str) -> bool {
        src.chars().any(|c| {
            let code = c as u32;
            (code <= 0x1F && !matches!(c, '\t' | '\n' | '\r'))
                || (0x7F..=0x9F).contains(&code)
                || matches!(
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
                        | '\u{2028}'..='\u{202E}'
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
        /// `2` = edit-CAS Sidecar YAML, `3` = Summary JSONL,
        /// `4` = Fix Plan (JSON), `5` = Apply Mechanical Fixes.
        ///
        /// Returns `1` on compile/fix success, `2` on expected diagnostic/manual rejection, `0` on bad input.
        pub fn compile(&mut self, in_len: usize, out_mode: u32) -> u32 {
            if out_mode > 5 {
                self.output = b"Unsupported output mode (expected 0..=5).".to_vec();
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

            if out_mode == 4 {
                let items = build_studio_fix_plan(src);
                let body = render_studio_fix_plan_json(&items);
                let auto_cnt = items.iter().filter(|i| i.fix_kind.auto_fixable()).count();
                let manual_cnt = items
                    .iter()
                    .filter(|i| i.fix_kind.requires_human_approval())
                    .count();
                self.output = body.into_bytes();
                self.status = format!(
                "FIX PLAN · items:{} · auto:{auto_cnt} · manual:{manual_cnt} · Fix Plan (JSON) · 0 Hz idle",
                items.len()
            )
            .into_bytes();
                return if manual_cnt > 0 { 2 } else { 1 };
            }
            if out_mode == 5 {
                let items = build_studio_fix_plan(src);
                return match apply_studio_mechanical_fixes(src, &items) {
                    Ok((updated, applied, skipped)) => {
                        self.output = updated.into_bytes();
                        self.status = format!(
                        "FIXED · applied:{applied} · skipped:{skipped} · Mechanical Apply · 0 Hz idle"
                    )
                    .into_bytes();
                        1
                    }
                    Err(err) => {
                        self.output = err.into_bytes();
                        self.status = b"REJECTED (fix error) \xc2\xb7 0 Hz idle".to_vec();
                        2
                    }
                };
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
                    self.status = format!("REJECTED ({count} diagnostic(s): {first}) · 0 Hz idle")
                        .into_bytes();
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
                let sidecar = cas::build_sidecar(&module_ir, src, 1);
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
                        self.status =
                            format!("REJECTED ({count} diagnostic(s): {first}) · 0 Hz idle")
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

    fn build_studio_fix_plan(src: &str) -> Vec<RepairItem> {
        let items = inspect::build_preparse_mechanical_repairs(src);
        if !items.is_empty() {
            return items;
        }
        let mut repairs = Vec::new();
        if let Err(diags) = check_source("studio.sn", src) {
            for (idx, d) in diags.into_iter().enumerate() {
                let action = match d.fix_kind {
                    FixKind::Mechanical => "apply_mechanical_fix",
                    FixKind::SignatureWidening => "review_signature_change",
                    FixKind::CapabilityChange => "review_effect_grant",
                    FixKind::ContractChange => "review_contract_change",
                    FixKind::StaleHandle => "refresh_cas_handle",
                    FixKind::SplitRequired => "split_edit_batch",
                    FixKind::PqcUnsafe => "reject_pqc_unsafe_op",
                };
                let edits = if matches!(d.fix_kind, FixKind::Mechanical) {
                    d.delta
                        .strip_prefix("replace:")
                        .filter(|_| {
                            let sb = d.span.start_byte;
                            let eb = d.span.end_byte;
                            sb < eb
                                && eb <= src.len()
                                && src.is_char_boundary(sb)
                                && src.is_char_boundary(eb)
                        })
                        .map(|rep| {
                            vec![TextEdit {
                                start_byte: d.span.start_byte,
                                end_byte: d.span.end_byte,
                                replacement: rep.to_owned(),
                                applicability: "machine_applicable",
                            }]
                        })
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                repairs.push(RepairItem {
                    code: d.code,
                    line: d.span.line,
                    col: d.span.col,
                    fn_name: d.fn_name,
                    handle: format!("@fn:{idx}"),
                    fix_kind: d.fix_kind,
                    action: action.to_owned(),
                    message: d.message,
                    edits,
                });
            }
        }
        repairs
    }

    fn push_json_str(out: &mut String, s: &str) {
        use std::fmt::Write as _;
        out.push('"');
        for ch in s.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '\u{2028}' => out.push_str("\\u2028"),
                '\u{2029}' => out.push_str("\\u2029"),
                c if (c as u32) < 0x20 || c == '\u{007F}' => {
                    let _ = write!(out, "\\u{:04x}", c as u32);
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }

    fn render_studio_fix_plan_json(items: &[RepairItem]) -> String {
        use std::fmt::Write as _;
        let mut auto_cnt = 0usize;
        let mut manual_cnt = 0usize;
        for item in items {
            if item.fix_kind.auto_fixable() {
                auto_cnt += 1;
            }
            if item.fix_kind.requires_human_approval() {
                manual_cnt += 1;
            }
        }
        let status = if items.is_empty() {
            "clean"
        } else {
            "needs_repair"
        };
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\"schema_version\":1,\"abi_version\":1,\"file\":\"studio.sn\",\"status\":\"{status}\",\"auto_fixable_count\":{auto_cnt},\"human_approval_count\":{manual_cnt},\"repairs\":["
        );
        for (idx, item) in items.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            out.push_str("{\"code\":");
            push_json_str(&mut out, &item.code);
            let _ = write!(out, ",\"line\":{},\"col\":{},\"fn\":", item.line, item.col);
            push_json_str(&mut out, &item.fn_name);
            out.push_str(",\"handle\":");
            push_json_str(&mut out, &item.handle);
            out.push_str(",\"fix_kind\":");
            push_json_str(&mut out, item.fix_kind.as_str());
            out.push_str(",\"action\":");
            push_json_str(&mut out, &item.action);
            let _ = write!(
                out,
                ",\"auto_fixable\":{},\"requires_human_approval\":{},\"msg\":",
                item.fix_kind.auto_fixable(),
                item.fix_kind.requires_human_approval()
            );
            push_json_str(&mut out, &item.message);
            out.push_str(",\"edits\":[");
            for (eidx, edit) in item.edits.iter().enumerate() {
                if eidx > 0 {
                    out.push(',');
                }
                let _ = write!(
                    out,
                    "{{\"start_byte\":{},\"end_byte\":{},\"replacement\":",
                    edit.start_byte, edit.end_byte
                );
                push_json_str(&mut out, &edit.replacement);
                out.push_str(",\"applicability\":");
                push_json_str(&mut out, edit.applicability);
                out.push('}');
            }
            out.push_str("]}");
        }
        out.push_str("]}");
        out
    }

    fn apply_studio_mechanical_fixes(
        src: &str,
        items: &[RepairItem],
    ) -> Result<(String, usize, usize), String> {
        let mut skipped = 0usize;
        let mut edits: Vec<&TextEdit> = Vec::new();
        let mut prev_end = 0usize;
        for item in items {
            if item.fix_kind != FixKind::Mechanical {
                skipped += 1;
                continue;
            }
            let mut has_applicable = false;
            for edit in &item.edits {
                if edit.applicability == "machine_applicable" {
                    if edit.start_byte > edit.end_byte
                        || edit.end_byte > src.len()
                        || !src.is_char_boundary(edit.start_byte)
                        || !src.is_char_boundary(edit.end_byte)
                    {
                        return Err("Invalid UTF-8 edit span rejected.".to_owned());
                    }
                    if edit.start_byte < prev_end {
                        return Err(
                            "Overlapping or unordered mechanical edits rejected.".to_owned()
                        );
                    }
                    prev_end = edit.end_byte;
                    has_applicable = true;
                    edits.push(edit);
                }
            }
            if !has_applicable {
                skipped += 1;
            }
        }
        let mut working = src.to_owned();
        let mut applied = 0usize;
        for edit in edits.into_iter().rev() {
            working.replace_range(edit.start_byte..edit.end_byte, &edit.replacement);
            applied += 1;
        }
        Ok((working, applied, skipped))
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
            let div_pos = c11.find("srx_sn_div_u64((uint64_t)(sn_v_n)").unwrap_or(0);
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
        fn ensures_no_trap_preset_compiles_in_all_four_modes() {
            let src = "@no_trap\npub fn safe_step(x: U64) -> U64 ! {} requires x < 10 else 0 ensures result > 0 {\n    x + 1\n}\n";
            for mode in 0..=3 {
                let (rc, out, status) = run_snippet(src, mode);
                assert_eq!(rc, 1, "mode {mode} failed: {out} / {status}");
                assert!(status.contains("no_trap:1"), "missing no_trap:1: {status}");
            }
        }

        #[test]
        fn fix_plan_and_mechanical_apply_modes_work() {
            let mut_src = "pub fn bump(x: U64) -> U64 ! {} {\n    let mut y: U64 = x;\n    y\n}\n";
            let (rc4, plan_json, st4) = run_snippet(mut_src, 4);
            assert_eq!(rc4, 1, "unexpected fix plan rc: {plan_json} / {st4}");
            assert!(
                plan_json.contains("\"fix_kind\":\"mechanical\""),
                "missing mechanical fix_kind: {plan_json}"
            );
            assert!(
                plan_json.contains("machine_applicable"),
                "missing machine_applicable: {plan_json}"
            );
            assert!(st4.contains("auto:"), "missing auto count: {st4}");

            let (rc5, fixed, st5) = run_snippet(mut_src, 5);
            assert_eq!(rc5, 1, "unexpected mechanical apply rc: {fixed} / {st5}");
            assert!(
                fixed.contains("let y: U64 = x;"),
                "expected mut stripped: {fixed}"
            );
            assert!(st5.contains("FIXED"), "missing FIXED status: {st5}");
            assert!(st5.contains("applied:1"), "expected applied:1: {st5}");

            let leak = "extern fn log_tick(v: I64) -> I64 ! { Io };\npub fn leaky(v: I64) -> I64 ! {} {\n    log_tick(v)\n}\n";
            let (rc_l4, leak_json, st_l4) = run_snippet(leak, 4);
            assert_eq!(rc_l4, 2, "manual EFF_LEAK should return 2: {leak_json}");
            assert!(st_l4.contains("manual:1"), "expected manual:1: {st_l4}");
            let (rc_l5, _leak_out, st_l5) = run_snippet(leak, 5);
            assert_eq!(rc_l5, 1, "apply should skip non-mechanical: {st_l5}");
            assert!(st_l5.contains("skipped:1"), "expected skipped:1: {st_l5}");
        }

        #[test]
        fn boot_js_is_event_driven_and_safe() {
            let js = crate::boot::STUDIO_BOOT_JS;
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

            for hostile in [
                "pub fn f() -> I64 ! {} { /* \x1b[31m */ 0 }\n",
                "pub fn f() -> I64 ! {} { /* \u{200B} */ 0 }\n",
                "pub fn f() -> I64 ! {} { /* \u{E0001} */ 0 }\n",
                "pub fn f() -> I64 ! {} { /* \u{FE0F} */ 0 }\n",
                "pub fn f() -> I64 ! {} { /* \u{2028} */ 0 }\n",
                "pub fn f() -> I64 ! {} { /* \x7f */ 0 }\n",
            ] {
                let (rc, out, _) = run_snippet(hostile, 0);
                assert_eq!(rc, 0, "expected rejection for {hostile:?}");
                assert!(out.contains("NUL or BiDi"));
            }
        }

        #[test]
        fn apply_mechanical_fixes_validates_spans_against_original_source_before_mutation() {
            let src = "let mut x = 1;";
            let inverted = vec![RepairItem {
                code: "SN_MECH".to_owned(),
                line: 1,
                col: 1,
                fn_name: "f".to_owned(),
                handle: "@fn:0".to_owned(),
                fix_kind: FixKind::Mechanical,
                action: "apply_mechanical_fix".to_owned(),
                message: "inverted".to_owned(),
                edits: vec![
                    TextEdit {
                        start_byte: 8,
                        end_byte: 4,
                        replacement: String::new(),
                        applicability: "machine_applicable",
                    },
                    TextEdit {
                        start_byte: 5,
                        end_byte: 7,
                        replacement: "yy".to_owned(),
                        applicability: "machine_applicable",
                    },
                ],
            }];
            assert!(apply_studio_mechanical_fixes(src, &inverted).is_err());

            // Second edit is out of bounds relative to `src` even though the first edit would lengthen `working`.
            let oob_after_growth = vec![RepairItem {
                code: "SN_MECH".to_owned(),
                line: 1,
                col: 1,
                fn_name: "f".to_owned(),
                handle: "@fn:0".to_owned(),
                fix_kind: FixKind::Mechanical,
                action: "apply_mechanical_fix".to_owned(),
                message: "oob".to_owned(),
                edits: vec![
                    TextEdit {
                        start_byte: 0,
                        end_byte: 3,
                        replacement: "x".repeat(32),
                        applicability: "machine_applicable",
                    },
                    TextEdit {
                        start_byte: src.len() + 2,
                        end_byte: src.len() + 4,
                        replacement: "y".to_owned(),
                        applicability: "machine_applicable",
                    },
                ],
            }];
            assert!(apply_studio_mechanical_fixes(src, &oob_after_growth).is_err());

            let mut json = String::new();
            push_json_str(&mut json, "a\u{2028}b\u{2029}c");
            assert_eq!(json, "\"a\\u2028b\\u2029c\"");
        }
    }
}
