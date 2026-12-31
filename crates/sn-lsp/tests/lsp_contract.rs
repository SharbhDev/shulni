//! End-to-end LSP 3.17 contract tests for `sn-lsp`.

use sn_lsp::LspServer;
use sn_lsp::json::{self, Json};
use sn_lsp::transport;
use srx_sn::frontend;
use srx_sn::guide;
use srx_sn::ir::TargetProfile;
use std::fs;
use std::io::{BufReader, Cursor, Write};
use std::process::{Command, Stdio};

fn frame_message(msg: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = write!(out, "Content-Length: {}\r\n\r\n{}", msg.len(), msg);
    out
}

fn read_all_frames(bytes: &[u8]) -> Result<Vec<Json>, String> {
    let mut reader = BufReader::new(Cursor::new(bytes));
    let mut out = Vec::new();
    while let Some(raw) = transport::read_message(&mut reader)? {
        out.push(json::parse_json(&raw)?);
    }
    Ok(out)
}

#[test]
fn lsp_lifecycle_initialize_diagnostics_hover_symbols_definition_formatting_and_shutdown()
-> Result<(), String> {
    let mut server = LspServer::new(TargetProfile::HostOsSlab);

    let init_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([("capabilities", Json::obj([]))])),
    ]));
    let init_out = server.handle_message(&init_req);
    assert_eq!(init_out.len(), 1);
    let init_resp = json::parse_json(&init_out[0])?;
    let caps = init_resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .ok_or("missing capabilities")?;
    let sync = caps
        .get("textDocumentSync")
        .ok_or("missing textDocumentSync capability")?;
    assert_eq!(sync.get("openClose").and_then(Json::as_bool), Some(true));
    assert_eq!(sync.get("change").and_then(Json::as_i64), Some(2));
    assert_eq!(sync.get("willSave").and_then(Json::as_bool), Some(true));
    assert_eq!(
        sync.get("willSaveWaitUntil").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        sync.get("save")
            .and_then(|s| s.get("includeText"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("hoverProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("documentSymbolProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("definitionProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("declarationProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("typeDefinitionProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("workspace")
            .and_then(|w| w.get("workspaceFolders"))
            .and_then(|wf| wf.get("supported"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("workspace")
            .and_then(|w| w.get("workspaceFolders"))
            .and_then(|wf| wf.get("changeNotifications"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("implementationProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("selectionRangeProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("callHierarchyProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("typeHierarchyProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("documentFormattingProvider")
            .and_then(Json::as_bool),
        Some(true)
    );
    let ca_kinds: Vec<&str> = caps
        .get("codeActionProvider")
        .and_then(|c| c.get("codeActionKinds"))
        .and_then(Json::as_array)
        .ok_or("missing codeActionKinds")?
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert!(
        ca_kinds.contains(&"quickfix") && ca_kinds.contains(&"source.organizeImports"),
        "unexpected codeActionKinds: {ca_kinds:?}"
    );
    assert_eq!(
        caps.get("documentOnTypeFormattingProvider")
            .and_then(|d| d.get("firstTriggerCharacter"))
            .and_then(Json::as_str),
        Some("}")
    );
    let exec_cmds: Vec<&str> = caps
        .get("executeCommandProvider")
        .and_then(|e| e.get("commands"))
        .and_then(Json::as_array)
        .ok_or("missing executeCommandProvider commands")?
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert!(
        exec_cmds.contains(&"sn-lsp.organizeImports")
            && exec_cmds.contains(&"sn-lsp.formatDocument"),
        "unexpected executeCommandProvider commands: {exec_cmds:?}"
    );
    assert_eq!(
        caps.get("documentLinkProvider")
            .and_then(|d| d.get("resolveProvider"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("codeLensProvider")
            .and_then(|c| c.get("resolveProvider"))
            .and_then(Json::as_bool),
        Some(true)
    );
    let file_ops = caps
        .get("workspace")
        .and_then(|w| w.get("fileOperations"))
        .ok_or("missing workspace.fileOperations capability")?;
    for key in ["didCreate", "didRename", "didDelete"] {
        assert!(
            file_ops
                .get(key)
                .and_then(|v| v.get("filters"))
                .and_then(Json::as_array)
                .is_some_and(|a| !a.is_empty()),
            "missing workspace.fileOperations.{key}.filters"
        );
    }
    assert_eq!(
        caps.get("linkedEditingRangeProvider")
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("diagnosticProvider")
            .and_then(|d| d.get("interFileDependencies"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("diagnosticProvider")
            .and_then(|d| d.get("workspaceDiagnostics"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("completionProvider")
            .and_then(|c| c.get("resolveProvider"))
            .and_then(Json::as_bool),
        Some(true)
    );

    // Open an intentionally unformatted valid .sn module (unsorted effects, extra spaces).
    let src = "\
pub struct Point {
    x: U32,
    y: U32,
}

pub enum Mode {
    Idle,
    Active(U32),
}

pub const LIMIT: U32 = 10

extern fn tick() -> U32 ! {Timer}

pub fn step(p: Point) -> U32 ! {Timer, Alloc} requires p.x < 100 {
    let _t = tick()
    p.x + p.y
}

pub fn caller(p: Point) -> U32 ! {Timer, Alloc} {
    step(p)
}
";
    let uri = "file:///workspace/demo.sn";
    let open_notif = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("languageId", Json::s("shulni")),
                    ("version", Json::Number(1)),
                    ("text", Json::s(src)),
                ]),
            )]),
        ),
    ]));
    let open_out = server.handle_message(&open_notif);
    assert_eq!(open_out.len(), 1);
    let diag_msg = json::parse_json(&open_out[0])?;
    assert_eq!(
        diag_msg.get("method").and_then(Json::as_str),
        Some("textDocument/publishDiagnostics")
    );
    let diags = diag_msg
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing diagnostics array")?;
    assert!(
        diags.is_empty(),
        "expected zero diagnostics, got: {diags:?}"
    );

    // Document symbols.
    let sym_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(2)),
        ("method", Json::s("textDocument/documentSymbol")),
        (
            "params",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
        ),
    ]));
    let sym_resp = json::parse_json(&server.handle_message(&sym_req)[0])?;
    let syms = sym_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing documentSymbol result")?;
    let sym_names: Vec<&str> = syms
        .iter()
        .filter_map(|s| s.get("name").and_then(Json::as_str))
        .collect();
    for expected in ["Point", "Mode", "LIMIT", "tick", "step", "caller"] {
        assert!(
            sym_names.contains(&expected),
            "missing symbol '{expected}' in {sym_names:?}"
        );
    }

    // Hover on `step` (line 14, col 8) and `Point` (line 0, col 12).
    let hover_fn_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(3)),
        ("method", Json::s("textDocument/hover")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(uri))])),
                (
                    "position",
                    Json::obj([("line", Json::Number(14)), ("character", Json::Number(8))]),
                ),
            ]),
        ),
    ]));
    let hover_fn_resp = json::parse_json(&server.handle_message(&hover_fn_req)[0])?;
    let hover_fn_md = hover_fn_resp
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(|c| c.get("value"))
        .and_then(Json::as_str)
        .ok_or("missing hover markdown for step")?;
    assert!(hover_fn_md.contains("fn step"));
    assert!(hover_fn_md.contains("Alloc, Timer"));
    assert!(hover_fn_md.contains("yielding"));
    assert!(hover_fn_md.contains("Contracts:* `1`"));

    let hover_st_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(4)),
        ("method", Json::s("textDocument/hover")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(uri))])),
                (
                    "position",
                    Json::obj([("line", Json::Number(0)), ("character", Json::Number(12))]),
                ),
            ]),
        ),
    ]));
    let hover_st_resp = json::parse_json(&server.handle_message(&hover_st_req)[0])?;
    let hover_st_md = hover_st_resp
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(|c| c.get("value"))
        .and_then(Json::as_str)
        .ok_or("missing hover markdown for Point")?;
    assert!(hover_st_md.contains("struct Point"));
    assert!(hover_st_md.contains("8 B"));

    // Go-to-definition from call site `step(p)` (line 20, col 5) -> declaration line 14.
    let def_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(5)),
        ("method", Json::s("textDocument/definition")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(uri))])),
                (
                    "position",
                    Json::obj([("line", Json::Number(20)), ("character", Json::Number(5))]),
                ),
            ]),
        ),
    ]));
    let def_resp = json::parse_json(&server.handle_message(&def_req)[0])?;
    let def_line = def_resp
        .get("result")
        .and_then(|r| r.get("range"))
        .and_then(|r| r.get("start"))
        .and_then(|s| s.get("line"))
        .and_then(Json::as_i64);
    assert_eq!(def_line, Some(14));

    // Formatting returns canonical output matching `srx_sn::frontend::format_module`.
    let fmt_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(6)),
        ("method", Json::s("textDocument/formatting")),
        (
            "params",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
        ),
    ]));
    let fmt_resp = json::parse_json(&server.handle_message(&fmt_req)[0])?;
    let edits = fmt_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing formatting edits")?;
    assert_eq!(edits.len(), 1);
    let new_text = edits[0]
        .get("newText")
        .and_then(Json::as_str)
        .ok_or("missing newText")?;
    let ast = frontend::parse_module("/workspace/demo.sn", src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(new_text, frontend::format_module(&ast));

    // Completion includes all 8 effects and local symbols, excludes all 8 forbidden keywords.
    let comp_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(7)),
        ("method", Json::s("textDocument/completion")),
        (
            "params",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
        ),
    ]));
    let comp_resp = json::parse_json(&server.handle_message(&comp_req)[0])?;
    let labels: Vec<&str> = comp_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing completion array")?
        .iter()
        .filter_map(|c| c.get("label").and_then(Json::as_str))
        .collect();
    for eff in guide::REQUIRED_EFFECTS {
        assert!(
            labels.contains(&eff),
            "missing effect '{eff}' in completion"
        );
    }
    for local in ["Point", "Mode", "LIMIT", "step", "caller"] {
        assert!(
            labels.contains(&local),
            "missing local symbol '{local}' in completion"
        );
    }
    for bad in guide::FORBIDDEN_KEYWORDS {
        assert!(
            !labels.contains(&bad),
            "forbidden keyword '{bad}' leaked into completion"
        );
    }

    // Shutdown + exit.
    let shutdown_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(8)),
        ("method", Json::s("shutdown")),
    ]));
    let shutdown_resp = json::parse_json(&server.handle_message(&shutdown_req)[0])?;
    assert_eq!(shutdown_resp.get("result"), Some(&Json::Null));
    let exit_notif = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("exit")),
    ]));
    assert!(server.handle_message(&exit_notif).is_empty());
    assert_eq!(server.exit_code(), Some(0));
    Ok(())
}

#[test]
fn lsp_diagnostics_code_actions_k_inv_12_scrub_and_mcu_profile() -> Result<(), String> {
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let init_mcu = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([(
                "initializationOptions",
                Json::obj([("profile", Json::s("rp2350"))]),
            )]),
        ),
    ]));
    let _ = server.handle_message(&init_mcu);
    assert_eq!(server.profile(), TargetProfile::McuStaticVault.into());

    let secret_token = "SRX-PQC-SK1:testsecret123";
    let bad_src = format!(
        "\
extern fn heap_alloc(n: U64) -> U64 ! {{Alloc}}
pub fn missing_eff() -> U64 {{
    heap_alloc(8)
}}
pub fn mutate_imm(x: &U64) -> U64 ! {{}} {{
    x = 2
    0
}}
pub fn bad_secret(k: Secret<U64>) -> U64 ! {{}} {{
    let _tok = \"{secret_token}\"
    k.clone()
}}
"
    );
    let uri = "file:///workspace/bad.sn";
    let open = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("version", Json::Number(1)),
                    ("text", Json::s(bad_src)),
                ]),
            )]),
        ),
    ]));
    let out = server.handle_message(&open);
    let diag_str = &out[0];
    assert!(
        !diag_str.contains(secret_token),
        "K-INV-12 violation: raw secret leaked in diagnostics: {diag_str}"
    );
    let diag_msg = json::parse_json(diag_str)?;
    let codes: Vec<&str> = diag_msg
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing diagnostics")?
        .iter()
        .filter_map(|d| d.get("code").and_then(Json::as_str))
        .collect();
    for want in ["SN_IR_01", "SN_MEM_01", "SN_MEM_03", "SN_INV_01"] {
        assert!(codes.contains(&want), "missing '{want}' in {codes:?}");
    }

    // Code actions include quickfix items with a concrete WorkspaceEdit for SN_IR_01.
    let ca_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(2)),
        ("method", Json::s("textDocument/codeAction")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(uri))])),
                (
                    "range",
                    Json::obj([
                        (
                            "start",
                            Json::obj([("line", Json::Number(0)), ("character", Json::Number(0))]),
                        ),
                        (
                            "end",
                            Json::obj([("line", Json::Number(12)), ("character", Json::Number(0))]),
                        ),
                    ]),
                ),
            ]),
        ),
    ]));
    let ca_resp = json::parse_json(&server.handle_message(&ca_req)[0])?;
    let actions = ca_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing codeAction array")?;
    assert!(!actions.is_empty(), "expected quickfix code actions");
    assert!(
        actions.iter().any(|a| {
            a.get("title")
                .and_then(Json::as_str)
                .is_some_and(|t| t.contains("SN_IR_01"))
                && a.get("edit").is_some()
        }),
        "expected SN_IR_01 quickfix with WorkspaceEdit, got: {actions:?}"
    );
    assert!(
        actions.iter().all(|a| {
            a.get("edit")
                .and_then(|e| e.get("changes"))
                .and_then(|c| c.get(uri))
                .and_then(Json::as_array)
                .is_some_and(|edits| !edits.is_empty())
        }),
        "expected every quickfix code action to carry a WorkspaceEdit, got: {actions:?}"
    );
    Ok(())
}

#[test]
fn lsp_code_actions_emit_workspace_edits_for_all_7_fix_kinds() -> Result<(), String> {
    use sn_lsp::analysis::{DocumentState, code_actions_json};
    use sn_lsp::text_pos::PositionEncoding;
    use srx_sn::frontend::FixKind;
    use srx_sn::inspect::RepairItem;

    let uri = "file:///workspace/all_kinds.sn";
    let secret = "SRX-PQC-SK1:neverleak999";
    let text = "pub fn demo() -> U64 ! {} {\n    0\n}\n";
    let cases = [
        (FixKind::Mechanical, "MECH_01", true, false, "mechanical"),
        (
            FixKind::SignatureWidening,
            "SIG_01",
            false,
            true,
            "signature-widening",
        ),
        (
            FixKind::CapabilityChange,
            "CAP_01",
            false,
            true,
            "capability-change",
        ),
        (
            FixKind::SplitRequired,
            "SPLIT_01",
            false,
            false,
            "split-required",
        ),
        (FixKind::PqcUnsafe, "PQC_01", false, true, "pqc-unsafe"),
        (
            FixKind::ContractChange,
            "CTR_01",
            false,
            true,
            "contract-change",
        ),
        (FixKind::StaleHandle, "CAS_01", false, false, "stale-handle"),
    ];
    let repair_items: Vec<RepairItem> = cases
        .iter()
        .map(|(fix_kind, code, _, _, _)| RepairItem {
            code: (*code).to_owned(),
            line: 2,
            col: 5,
            fn_name: "demo".to_owned(),
            handle: "@fn:0".to_owned(),
            fix_kind: *fix_kind,
            action: format!("repair {secret}"),
            message: format!("detail {secret}"),
            edits: Vec::new(),
        })
        .collect();
    let doc = DocumentState {
        uri: uri.to_owned(),
        path: "/workspace/all_kinds.sn".to_owned(),
        version: 1,
        text: text.to_owned(),
        content_hash: String::new(),
        ast: None,
        ir: None,
        diagnostics: Vec::new(),
        repair_items,
        position_encoding: PositionEncoding::Utf16,
    };
    let rendered = code_actions_json(&doc, 0, 10);
    let raw = json::to_json_string(&rendered);
    assert!(
        !raw.contains(secret),
        "K-INV-12 violation in 7-kind codeAction output: {raw}"
    );
    let actions = rendered
        .as_array()
        .ok_or("expected array of code actions")?;
    assert_eq!(actions.len(), 7);
    for (action, (_, code, want_auto, want_human, want_label)) in actions.iter().zip(cases.iter()) {
        assert_eq!(
            action.get("isPreferred").and_then(Json::as_bool),
            Some(*want_auto),
            "isPreferred mismatch for {code}"
        );
        let data = action.get("data").ok_or("missing data metadata")?;
        assert_eq!(
            data.get("fixKind").and_then(Json::as_str),
            Some(*want_label)
        );
        assert_eq!(
            data.get("autoFixable").and_then(Json::as_bool),
            Some(*want_auto)
        );
        assert_eq!(
            data.get("requiresHumanApproval").and_then(Json::as_bool),
            Some(*want_human)
        );
        let edits = action
            .get("edit")
            .and_then(|e| e.get("changes"))
            .and_then(|c| c.get(uri))
            .and_then(Json::as_array)
            .ok_or("missing edit.changes array")?;
        assert_eq!(edits.len(), 1, "expected 1 edit for {code}");
        let new_text = edits[0]
            .get("newText")
            .and_then(Json::as_str)
            .ok_or("missing newText")?;
        assert!(
            new_text.contains(want_label) && new_text.contains("    // srx-sn("),
            "unexpected scaffold for {code}: {new_text:?}"
        );
    }
    Ok(())
}

#[test]
fn lsp_binary_stdio_roundtrip_and_version_flag() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-lsp");
    let ver = Command::new(bin)
        .arg("--version")
        .output()
        .map_err(|e| format!("spawn sn-lsp --version: {e}"))?;
    assert!(ver.status.success());
    assert!(
        String::from_utf8_lossy(&ver.stdout)
            .contains(&format!("sn-lsp {}", env!("CARGO_PKG_VERSION")))
    );

    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn sn-lsp: {e}"))?;

    let mut payload = Vec::new();
    payload.extend_from_slice(&frame_message(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    ));
    payload.extend_from_slice(&frame_message(
        r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///tmp/a.sn","version":1,"text":"pub fn ok() -> U32 ! {} { 7 }\n"}}}"#,
    ));
    payload.extend_from_slice(&frame_message(
        r#"{"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":{"uri":"file:///tmp/a.sn"}}}"#,
    ));
    payload.extend_from_slice(&frame_message(
        r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#,
    ));
    payload.extend_from_slice(&frame_message(r#"{"jsonrpc":"2.0","method":"exit"}"#));

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&payload)
            .map_err(|e| format!("write stdin: {e}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait sn-lsp: {e}"))?;
    assert!(
        output.status.success(),
        "sn-lsp exited with {:?}",
        output.status.code()
    );
    let msgs = read_all_frames(&output.stdout)?;
    assert_eq!(msgs.len(), 4, "expected init + 2 diag notifs + shutdown");
    Ok(())
}

#[test]
fn lsp_transport_rejects_oversized_or_malformed_frames() -> Result<(), String> {
    let oversized = format!(
        "Content-Length: {}\r\n\r\n{{}}",
        transport::MAX_LSP_MESSAGE_BYTES + 1
    );
    let mut reader = BufReader::new(Cursor::new(oversized.as_bytes()));
    assert!(transport::read_message(&mut reader).is_err());

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let bad_json = server.handle_message("{not valid json");
    let bad_resp = json::parse_json(&bad_json[0])?;
    assert_eq!(
        bad_resp
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(Json::as_i64),
        Some(-32700)
    );

    let unknown_method = server
        .handle_message(r#"{"jsonrpc":"2.0","id":9,"method":"workspace/unsupported","params":{}}"#);
    let unknown_resp = json::parse_json(&unknown_method[0])?;
    assert_eq!(
        unknown_resp
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(Json::as_i64),
        Some(-32601)
    );
    Ok(())
}

#[test]
fn lsp_semantic_tokens_and_effect_contract_inlay_hints() -> Result<(), String> {
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let init_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([("capabilities", Json::obj([]))])),
    ]));
    let init_resp = json::parse_json(&server.handle_message(&init_req)[0])?;
    let caps = init_resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .ok_or("missing capabilities")?;
    assert_eq!(
        caps.get("inlayHintProvider")
            .and_then(|p| p.get("resolveProvider"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert!(caps.get("semanticTokensProvider").is_some());
    assert_eq!(
        caps.get("semanticTokensProvider")
            .and_then(|s| s.get("range"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("semanticTokensProvider")
            .and_then(|s| s.get("full"))
            .and_then(|f| f.get("delta"))
            .and_then(Json::as_bool),
        Some(true)
    );

    let src = "\
// doc comment
@crypto_leaf
pub fn pure_add(a: U32, b: U32) -> U32 ! {} requires a < 10 {
    a + b
}

extern fn read_byte() -> U8 ! {Io}

pub fn load() -> U8 ! {Io} {
    read_byte()
}
";
    let uri = "file:///workspace/hints.sn";
    let open_notif = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("languageId", Json::s("shulni")),
                    ("version", Json::Number(1)),
                    ("text", Json::s(src)),
                ]),
            )]),
        ),
    ]));
    let _ = server.handle_message(&open_notif);

    let tok_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(2)),
        ("method", Json::s("textDocument/semanticTokens/full")),
        (
            "params",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
        ),
    ]));
    let tok_resp = json::parse_json(&server.handle_message(&tok_req)[0])?;
    let data = tok_resp
        .get("result")
        .and_then(|r| r.get("data"))
        .and_then(Json::as_array)
        .ok_or("missing semanticTokens data")?;
    assert!(!data.is_empty());
    assert_eq!(data.len() % 5, 0, "semantic tokens must be 5-tuples");
    let token_types: Vec<i64> = data
        .as_chunks::<5>()
        .0
        .iter()
        .filter_map(|c| c[3].as_i64())
        .collect();
    for expected_kind in [0, 1, 2, 3, 4, 7] {
        assert!(
            token_types.contains(&expected_kind),
            "missing token type {expected_kind} in {token_types:?}"
        );
    }

    let hint_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(3)),
        ("method", Json::s("textDocument/inlayHint")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(uri))])),
                (
                    "range",
                    Json::obj([
                        (
                            "start",
                            Json::obj([("line", Json::Number(0)), ("character", Json::Number(0))]),
                        ),
                        (
                            "end",
                            Json::obj([("line", Json::Number(20)), ("character", Json::Number(0))]),
                        ),
                    ]),
                ),
            ]),
        ),
    ]));
    let hint_resp = json::parse_json(&server.handle_message(&hint_req)[0])?;
    let hints = hint_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing inlayHint array")?;
    let labels: Vec<&str> = hints
        .iter()
        .filter_map(|h| h.get("label").and_then(Json::as_str))
        .collect();
    assert!(
        labels
            .iter()
            .any(|l| l.contains("@crypto_leaf") && l.contains("1 contract")),
        "expected @crypto_leaf contract hint in {labels:?}"
    );
    assert!(
        labels.iter().any(|l| l.contains("! {Io}")),
        "expected ! {{Io}} hint in {labels:?}"
    );
    Ok(())
}

#[test]
fn lsp_workspace_package_definition_symbols_references_and_signature_help() -> Result<(), String> {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;
    let srxd_path = repo_root.join("stdlib/sharbh-core/src/srxd.sn");
    let srxd_src = std::fs::read_to_string(&srxd_path).map_err(|e| format!("read srxd.sn: {e}"))?;
    let srxd_uri = sn_lsp::workspace::path_to_file_uri(&srxd_path);
    let root_uri = sn_lsp::workspace::path_to_file_uri(repo_root);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let init_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([
                ("rootUri", Json::s(&root_uri)),
                ("capabilities", Json::obj([])),
            ]),
        ),
    ]));
    let init_resp = json::parse_json(&server.handle_message(&init_req)[0])?;
    let caps = init_resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .ok_or("missing capabilities")?;
    assert_eq!(
        caps.get("workspaceSymbolProvider")
            .and_then(|w| w.get("resolveProvider"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("codeActionProvider")
            .and_then(|c| c.get("resolveProvider"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("monikerProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert!(
        caps.get("workspace")
            .and_then(|w| w.get("fileOperations"))
            .and_then(|f| f.get("willRename"))
            .and_then(|r| r.get("filters"))
            .and_then(Json::as_array)
            .is_some_and(|a| !a.is_empty()),
        "missing workspace.fileOperations.willRename.filters"
    );
    assert_eq!(
        caps.get("referencesProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert!(caps.get("signatureHelpProvider").is_some());

    // 1. Package-aware didOpen on stdlib/sharbh-core/src/srxd.sn has zero false import errors.
    let open_notif = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(&srxd_uri)),
                    ("languageId", Json::s("shulni")),
                    ("version", Json::Number(1)),
                    ("text", Json::s(&srxd_src)),
                ]),
            )]),
        ),
    ]));
    let diag_msg = json::parse_json(&server.handle_message(&open_notif)[0])?;
    let diags = diag_msg
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing diagnostics array")?;
    assert!(
        diags.is_empty(),
        "expected zero diagnostics on package file srxd.sn, got: {diags:?}"
    );

    // 2. Cross-dependency go-to-definition: `slab_acquire` -> stdlib/sn-base/src/lease.sn.
    let (acq_line, acq_col) = srxd_src
        .lines()
        .enumerate()
        .find_map(|(ln, text)| {
            if text.contains("slab_acquire(") {
                text.find("slab_acquire(").map(|col| (ln, col + 2))
            } else {
                None
            }
        })
        .ok_or("slab_acquire call not found in srxd.sn")?;
    let def_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(2)),
        ("method", Json::s("textDocument/definition")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(&srxd_uri))])),
                (
                    "position",
                    Json::obj([
                        ("line", Json::Number(acq_line as i64)),
                        ("character", Json::Number(acq_col as i64)),
                    ]),
                ),
            ]),
        ),
    ]));
    let def_resp = json::parse_json(&server.handle_message(&def_req)[0])?;
    let def_uri = def_resp
        .get("result")
        .and_then(|r| r.get("uri"))
        .and_then(Json::as_str)
        .ok_or_else(|| format!("missing definition uri in {def_resp:?}"))?;
    assert!(
        def_uri.ends_with("sn-base/src/lease.sn"),
        "expected sn-base/src/lease.sn, got {def_uri}"
    );

    // 3. workspace/symbol finds `slab_acquire` across workspace packages.
    let ws_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(3)),
        ("method", Json::s("workspace/symbol")),
        ("params", Json::obj([("query", Json::s("slab_"))])),
    ]));
    let ws_resp = json::parse_json(&server.handle_message(&ws_req)[0])?;
    let ws_syms = ws_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing workspace symbols")?;
    assert!(
        ws_syms
            .iter()
            .any(|s| s.get("name").and_then(Json::as_str) == Some("slab_acquire")),
        "expected slab_acquire in workspace/symbol results"
    );

    // 4. textDocument/references skips comments & strings and honors includeDeclaration.
    let ref_src = "\
// helper_fn in comment
pub fn helper_fn(a: U64, b: U64) -> U64 ! {Timer} requires a < 100 {
    a + b
}

pub fn use_helper(x: U64) -> U64 ! {Timer} {
    let label = \"helper_fn\"
    helper_fn(x, 1)
}
";
    let ref_uri = "file:///tmp/sn-lsp-ref-test.sn";
    let mut ref_server = LspServer::new(TargetProfile::HostOsSlab);
    ref_server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(ref_uri)),
                    ("languageId", Json::s("shulni")),
                    ("version", Json::Number(1)),
                    ("text", Json::s(ref_src)),
                ]),
            )]),
        ),
    ])));
    let ref_req = |id: i64, include_decl: bool| {
        json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(id)),
            ("method", Json::s("textDocument/references")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(ref_uri))])),
                    (
                        "position",
                        Json::obj([("line", Json::Number(7)), ("character", Json::Number(6))]),
                    ),
                    (
                        "context",
                        Json::obj([("includeDeclaration", Json::Bool(include_decl))]),
                    ),
                ]),
            ),
        ]))
    };
    let with_decl = json::parse_json(&ref_server.handle_message(&ref_req(10, true))[0])?;
    let without_decl = json::parse_json(&ref_server.handle_message(&ref_req(11, false))[0])?;
    let n_with = with_decl
        .get("result")
        .and_then(Json::as_array)
        .map(<[_]>::len)
        .unwrap_or(0);
    let n_without = without_decl
        .get("result")
        .and_then(Json::as_array)
        .map(<[_]>::len)
        .unwrap_or(0);
    assert_eq!(
        n_with, 2,
        "expected decl + 1 call (comment & string ignored)"
    );
    assert_eq!(n_without, 1, "expected only 1 call without declaration");

    // 5. textDocument/signatureHelp returns activeParameter 0 and 1 with effects + contracts.
    let sig_req = |id: i64, col: i64| {
        json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(id)),
            ("method", Json::s("textDocument/signatureHelp")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(ref_uri))])),
                    (
                        "position",
                        Json::obj([("line", Json::Number(7)), ("character", Json::Number(col))]),
                    ),
                ]),
            ),
        ]))
    };
    let sig0 = json::parse_json(&ref_server.handle_message(&sig_req(20, 14))[0])?;
    let sig1 = json::parse_json(&ref_server.handle_message(&sig_req(21, 18))[0])?;
    assert_eq!(
        sig0.get("result")
            .and_then(|r| r.get("activeParameter"))
            .and_then(Json::as_i64),
        Some(0)
    );
    assert_eq!(
        sig1.get("result")
            .and_then(|r| r.get("activeParameter"))
            .and_then(Json::as_i64),
        Some(1)
    );
    let doc_md = sig1
        .get("result")
        .and_then(|r| r.get("signatures"))
        .and_then(Json::as_array)
        .and_then(|arr| arr.first())
        .and_then(|s| s.get("documentation"))
        .and_then(|d| d.get("value"))
        .and_then(Json::as_str)
        .unwrap_or("");
    assert!(doc_md.contains("! {Timer}"), "expected effects in {doc_md}");
    assert!(
        doc_md.contains("1` requires"),
        "expected contracts summary in {doc_md}"
    );
    Ok(())
}

#[test]
fn lsp_document_highlight_folding_ranges_and_workspace_rename() -> Result<(), String> {
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let init_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([])),
    ]));
    let init_resp = json::parse_json(&server.handle_message(&init_req)[0])?;
    let caps = init_resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .ok_or("missing capabilities")?;
    assert_eq!(
        caps.get("documentHighlightProvider")
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("foldingRangeProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("renameProvider")
            .and_then(|r| r.get("prepareProvider"))
            .and_then(Json::as_bool),
        Some(true)
    );

    let lib_uri = "file:///tmp/sn-lsp-rename-lib.sn";
    let main_uri = "file:///tmp/sn-lsp-rename-main.sn";
    let lib_src = "\
// Header line one
// Header line two
pub fn compute_sum(x: U64) -> U64 ! {} {
    let mut acc = x;
    acc = acc + 1;
    acc
}
";
    let main_src = "\
pub fn run() -> U64 ! {} {
    compute_sum(4)
}
";
    for (uri, src) in [(lib_uri, lib_src), (main_uri, main_src)] {
        server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("languageId", Json::s("shulni")),
                        ("version", Json::Number(1)),
                        ("text", Json::s(src)),
                    ]),
                )]),
            ),
        ])));
    }

    // 1. documentHighlight distinguishes write (3) vs read (2) and ignores keywords.
    let hl_req = |id: i64, line: i64, col: i64| {
        json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(id)),
            ("method", Json::s("textDocument/documentHighlight")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(lib_uri))])),
                    (
                        "position",
                        Json::obj([
                            ("line", Json::Number(line)),
                            ("character", Json::Number(col)),
                        ]),
                    ),
                ]),
            ),
        ]))
    };
    let hl_acc = json::parse_json(&server.handle_message(&hl_req(2, 3, 12))[0])?;
    let acc_items = hl_acc
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing highlights array")?;
    assert_eq!(acc_items.len(), 4);
    let kinds: Vec<i64> = acc_items
        .iter()
        .filter_map(|item| item.get("kind").and_then(Json::as_i64))
        .collect();
    assert_eq!(kinds, vec![3, 3, 2, 2]);

    let hl_kw = json::parse_json(&server.handle_message(&hl_req(3, 2, 1))[0])?;
    assert_eq!(
        hl_kw.get("result").and_then(Json::as_array).map(<[_]>::len),
        Some(0)
    );

    // 2. foldingRange emits both comment and region folds.
    let fold_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(4)),
        ("method", Json::s("textDocument/foldingRange")),
        (
            "params",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(lib_uri))]))]),
        ),
    ]));
    let fold_resp = json::parse_json(&server.handle_message(&fold_req)[0])?;
    let folds = fold_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing folding ranges")?;
    assert!(folds.iter().any(|f| {
        f.get("kind").and_then(Json::as_str) == Some("comment")
            && f.get("startLine").and_then(Json::as_i64) == Some(0)
            && f.get("endLine").and_then(Json::as_i64) == Some(1)
    }));
    assert!(folds.iter().any(|f| {
        f.get("kind").and_then(Json::as_str) == Some("region")
            && f.get("startLine").and_then(Json::as_i64) == Some(2)
            && f.get("endLine").and_then(Json::as_i64) == Some(6)
    }));

    // 3. prepareRename accepts identifiers and rejects keywords / primitive types.
    let prep_req = |id: i64, line: i64, col: i64| {
        json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(id)),
            ("method", Json::s("textDocument/prepareRename")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(lib_uri))])),
                    (
                        "position",
                        Json::obj([
                            ("line", Json::Number(line)),
                            ("character", Json::Number(col)),
                        ]),
                    ),
                ]),
            ),
        ]))
    };
    let prep_ok = json::parse_json(&server.handle_message(&prep_req(5, 2, 8))[0])?;
    assert_eq!(
        prep_ok
            .get("result")
            .and_then(|r| r.get("placeholder"))
            .and_then(Json::as_str),
        Some("compute_sum")
    );
    let prep_kw = json::parse_json(&server.handle_message(&prep_req(6, 2, 1))[0])?;
    assert_eq!(prep_kw.get("result"), Some(&Json::Null));
    let prep_ty = json::parse_json(&server.handle_message(&prep_req(7, 2, 22))[0])?;
    assert_eq!(prep_ty.get("result"), Some(&Json::Null));

    // 4. Multi-file rename edits both lib.sn and main.sn.
    let rename_req = |id: i64, new_name: &str| {
        json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(id)),
            ("method", Json::s("textDocument/rename")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(lib_uri))])),
                    (
                        "position",
                        Json::obj([("line", Json::Number(2)), ("character", Json::Number(8))]),
                    ),
                    ("newName", Json::s(new_name)),
                ]),
            ),
        ]))
    };
    let ren_ok = json::parse_json(&server.handle_message(&rename_req(8, "total_sum"))[0])?;
    let changes = ren_ok
        .get("result")
        .and_then(|r| r.get("changes"))
        .and_then(Json::as_object)
        .ok_or("missing rename changes map")?;
    assert_eq!(changes.len(), 2);
    assert!(changes.contains_key(lib_uri));
    assert!(changes.contains_key(main_uri));

    // 5. Invalid rename targets fail closed with JSON-RPC -32602.
    for (idx, bad) in ["fn", "async", "123bad"].iter().enumerate() {
        let err_resp =
            json::parse_json(&server.handle_message(&rename_req(10 + idx as i64, bad))[0])?;
        assert_eq!(
            err_resp
                .get("error")
                .and_then(|e| e.get("code"))
                .and_then(Json::as_i64),
            Some(-32602),
            "expected -32602 for `{bad}`, got {err_resp:?}"
        );
    }
    Ok(())
}

#[test]
fn lsp_seam_contracts_no_trap_trusted_extern_hover_hints_completion_sighelp_and_diagnostics()
-> Result<(), String> {
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let init_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([("capabilities", Json::obj([]))])),
    ]));
    let _ = server.handle_message(&init_req);

    // 1. Valid document covering @allow_secret, @trusted_extern, @no_trap, and requires ... else.
    let ok_src = "\
@allow_secret
extern fn sink(k: Secret<Bytes>) -> U32 ! {}

@no_trap
@trusted_extern
extern fn hw_step(n: U64) -> U64 ! {}

@no_trap
pub fn guarded(x: U64) -> U64 ! {} requires x > 0 else 7 ensures result > 0 {
    hw_step(x)
}

pub fn caller(v: U64) -> U64 ! {} {
    guarded(v)
}
";
    let ok_uri = "file:///workspace/seam_ok.sn";
    let open_ok = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(ok_uri)),
                    ("languageId", Json::s("shulni")),
                    ("version", Json::Number(1)),
                    ("text", Json::s(ok_src)),
                ]),
            )]),
        ),
    ]));
    let diag_ok = json::parse_json(&server.handle_message(&open_ok)[0])?;
    let diags_ok = diag_ok
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing diagnostics array")?;
    assert!(
        diags_ok.is_empty(),
        "expected zero diagnostics on valid seam doc, got: {diags_ok:?}"
    );

    // Semantic tokens emit decorator (3) and keyword (0).
    let tok_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(2)),
        ("method", Json::s("textDocument/semanticTokens/full")),
        (
            "params",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(ok_uri))]))]),
        ),
    ]));
    let tok_resp = json::parse_json(&server.handle_message(&tok_req)[0])?;
    let tok_data = tok_resp
        .get("result")
        .and_then(|r| r.get("data"))
        .and_then(Json::as_array)
        .ok_or("missing semanticTokens data")?;
    let tok_types: Vec<i64> = tok_data
        .as_chunks::<5>()
        .0
        .iter()
        .filter_map(|c| c[3].as_i64())
        .collect();
    assert!(tok_types.contains(&3), "expected decorator token");
    assert!(tok_types.contains(&0), "expected keyword token");

    // Hover on no_trap, trusted_extern, guarded, and hw_step.
    let hover_at = |srv: &mut LspServer, id: i64, line: i64, ch: i64| -> Result<String, String> {
        let req = json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(id)),
            ("method", Json::s("textDocument/hover")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(ok_uri))])),
                    (
                        "position",
                        Json::obj([
                            ("line", Json::Number(line)),
                            ("character", Json::Number(ch)),
                        ]),
                    ),
                ]),
            ),
        ]));
        let resp = json::parse_json(&srv.handle_message(&req)[0])?;
        Ok(resp
            .get("result")
            .and_then(|r| r.get("contents"))
            .and_then(|c| c.get("value"))
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_owned())
    };
    let h_nt = hover_at(&mut server, 3, 3, 2)?;
    assert!(h_nt.contains("@no_trap"), "got: {h_nt}");
    let h_te = hover_at(&mut server, 4, 4, 2)?;
    assert!(h_te.contains("@trusted_extern"), "got: {h_te}");
    let h_guarded = hover_at(&mut server, 5, 8, 8)?;
    assert!(
        h_guarded.contains("@no_trap") && h_guarded.contains("Seam Guards"),
        "got: {h_guarded}"
    );
    let h_hw = hover_at(&mut server, 6, 5, 11)?;
    assert!(h_hw.contains("@trusted_extern"), "got: {h_hw}");

    // Inlay hints include @no_trap, guard, and @trusted_extern.
    let hint_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(7)),
        ("method", Json::s("textDocument/inlayHint")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(ok_uri))])),
                (
                    "range",
                    Json::obj([
                        (
                            "start",
                            Json::obj([("line", Json::Number(0)), ("character", Json::Number(0))]),
                        ),
                        (
                            "end",
                            Json::obj([("line", Json::Number(20)), ("character", Json::Number(0))]),
                        ),
                    ]),
                ),
            ]),
        ),
    ]));
    let hint_resp = json::parse_json(&server.handle_message(&hint_req)[0])?;
    let hint_labels: Vec<&str> = hint_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing inlayHint array")?
        .iter()
        .filter_map(|h| h.get("label").and_then(Json::as_str))
        .collect();
    assert!(
        hint_labels
            .iter()
            .any(|l| l.contains("@no_trap") && l.contains("guard")),
        "got: {hint_labels:?}"
    );
    assert!(
        hint_labels.iter().any(|l| l.contains("@trusted_extern")),
        "got: {hint_labels:?}"
    );

    // Document symbols include @no_trap and @trusted_extern in details.
    let sym_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(8)),
        ("method", Json::s("textDocument/documentSymbol")),
        (
            "params",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(ok_uri))]))]),
        ),
    ]));
    let sym_resp = json::parse_json(&server.handle_message(&sym_req)[0])?;
    let sym_details: Vec<&str> = sym_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing documentSymbol array")?
        .iter()
        .filter_map(|s| s.get("detail").and_then(Json::as_str))
        .collect();
    assert!(
        sym_details
            .iter()
            .any(|d| d.contains("@no_trap") && d.contains("guard")),
        "got: {sym_details:?}"
    );
    assert!(
        sym_details.iter().any(|d| d.contains("@trusted_extern")),
        "got: {sym_details:?}"
    );

    // Completion includes all 4 canonical item attributes.
    let comp_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(9)),
        ("method", Json::s("textDocument/completion")),
        (
            "params",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(ok_uri))]))]),
        ),
    ]));
    let comp_resp = json::parse_json(&server.handle_message(&comp_req)[0])?;
    let comp_labels: Vec<&str> = comp_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing completion array")?
        .iter()
        .filter_map(|c| c.get("label").and_then(Json::as_str))
        .collect();
    for attr in [
        "@allow_secret",
        "@crypto_leaf",
        "@no_trap",
        "@trusted_extern",
    ] {
        assert!(
            comp_labels.contains(&attr),
            "missing completion attribute '{attr}'"
        );
    }

    // SignatureHelp inside guarded(v) includes @no_trap and seam guard.
    let sig_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(10)),
        ("method", Json::s("textDocument/signatureHelp")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(ok_uri))])),
                (
                    "position",
                    Json::obj([("line", Json::Number(13)), ("character", Json::Number(12))]),
                ),
            ]),
        ),
    ]));
    let sig_resp = json::parse_json(&server.handle_message(&sig_req)[0])?;
    let sig_obj = sig_resp
        .get("result")
        .and_then(|r| r.get("signatures"))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .ok_or("missing signatureHelp entry")?;
    let sig_label = sig_obj.get("label").and_then(Json::as_str).unwrap_or("");
    let sig_doc = sig_obj
        .get("documentation")
        .and_then(|d| d.get("value"))
        .and_then(Json::as_str)
        .unwrap_or("");
    assert!(sig_label.contains("@no_trap"), "got: {sig_label}");
    assert!(sig_doc.contains("seam guard"), "got: {sig_doc}");

    // 2. Invalid @no_trap document reports SN_NO_TRAP_VIOLATION, SN_NO_TRAP_EXTERN_TRUST,
    //    and SN_NO_TRAP_REQUIRES_ELSE plus code actions.
    let bad_src = "\
@no_trap
extern fn untrusted_ext(x: U64) -> U64 ! {}

@no_trap
pub fn broken(a: U64, b: U64) -> U64 ! {} requires a > 0 {
    let _u: U64 = untrusted_ext(a)
    a / b
}
";
    let bad_uri = "file:///workspace/seam_bad.sn";
    let open_bad = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(bad_uri)),
                    ("languageId", Json::s("shulni")),
                    ("version", Json::Number(1)),
                    ("text", Json::s(bad_src)),
                ]),
            )]),
        ),
    ]));
    let diag_bad = json::parse_json(&server.handle_message(&open_bad)[0])?;
    let bad_codes: Vec<&str> = diag_bad
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing bad diagnostics")?
        .iter()
        .filter_map(|d| d.get("code").and_then(Json::as_str))
        .collect();
    for expected in [
        "SN_NO_TRAP_VIOLATION",
        "SN_NO_TRAP_EXTERN_TRUST",
        "SN_NO_TRAP_REQUIRES_ELSE",
    ] {
        assert!(
            bad_codes.contains(&expected),
            "missing '{expected}' in {bad_codes:?}"
        );
    }

    let ca_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(11)),
        ("method", Json::s("textDocument/codeAction")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(bad_uri))])),
                (
                    "range",
                    Json::obj([
                        (
                            "start",
                            Json::obj([("line", Json::Number(0)), ("character", Json::Number(0))]),
                        ),
                        (
                            "end",
                            Json::obj([("line", Json::Number(10)), ("character", Json::Number(0))]),
                        ),
                    ]),
                ),
            ]),
        ),
    ]));
    let ca_resp = json::parse_json(&server.handle_message(&ca_req)[0])?;
    let ca_titles: Vec<&str> = ca_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing codeAction array")?
        .iter()
        .filter_map(|a| a.get("title").and_then(Json::as_str))
        .collect();
    for expected in [
        "SN_NO_TRAP_VIOLATION",
        "SN_NO_TRAP_EXTERN_TRUST",
        "SN_NO_TRAP_REQUIRES_ELSE",
    ] {
        assert!(
            ca_titles.iter().any(|t| t.contains(expected)),
            "missing codeAction for '{expected}' in {ca_titles:?}"
        );
    }
    Ok(())
}

#[test]
fn lsp_airgapped_depot_definition_symbols_references_sighelp_tamper_and_cli() -> Result<(), String>
{
    use std::fs;
    use std::process::{Command, Stdio};
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let root = std::env::temp_dir().join(format!("sn-lsp-depot-{}-{nanos}", std::process::id()));
    let depot = root.join("depot");
    let dep_dir = depot.join("dep-math");
    let app_dir = root.join("app");
    fs::create_dir_all(dep_dir.join("src")).map_err(|e| e.to_string())?;
    fs::create_dir_all(app_dir.join("src")).map_err(|e| e.to_string())?;

    let dep_manifest =
        "[package]\nname = \"dep_math\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
    let dep_src = "pub fn twice(x: U64) -> U64 ! {} {\n    x * 2\n}\n";
    fs::write(dep_dir.join("sn.toml"), dep_manifest).map_err(|e| e.to_string())?;
    fs::write(dep_dir.join("src/lib.sn"), dep_src).map_err(|e| e.to_string())?;
    let loaded_dep = srx_sn::pkg::load_package(&dep_dir.join("sn.toml"))
        .map_err(|e| format!("load dep failed: {e:?}"))?;
    fs::write(
        dep_dir.join("sn.lock"),
        srx_sn::pkg::render_lockfile(&loaded_dep.lock),
    )
    .map_err(|e| e.to_string())?;

    let write_depot_yaml = |mcu_ready: bool| -> Result<(), String> {
        let sha = srx_sn::depot::compute_materialized_bundle_sha256(
            &dep_dir,
            "dep_math",
            "0.1.0",
            "src/lib.sn",
            mcu_ready,
        )?;
        let yaml = format!(
            "schema_version: 1\nroot_name: \"dep_math\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep_math\"\n    version: \"0.1.0\"\n    dir_name: \"dep-math\"\n    sha256: \"{sha}\"\n    mcu_ready: {mcu_ready}\n"
        );
        fs::write(depot.join("sn.depot.yaml"), yaml).map_err(|e| e.to_string())
    };
    write_depot_yaml(true)?;

    let app_manifest = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\ndep_math = { path = \"../does-not-exist\" }\n";
    let app_src = "use dep_math::twice\n\npub fn run(v: U64) -> U64 ! {} {\n    twice(v)\n}\n";
    let app_file = app_dir.join("src/lib.sn");
    fs::write(app_dir.join("sn.toml"), app_manifest).map_err(|e| e.to_string())?;
    fs::write(&app_file, app_src).map_err(|e| e.to_string())?;

    let app_uri = sn_lsp::workspace::path_to_file_uri(&app_file);
    let dep_uri = sn_lsp::workspace::path_to_file_uri(&dep_dir.join("src/lib.sn"));
    let app_root_uri = sn_lsp::workspace::path_to_file_uri(&app_dir);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let init_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([
                ("rootUri", Json::s(&app_root_uri)),
                (
                    "initializationOptions",
                    Json::obj([("depotDir", Json::s(depot.display().to_string()))]),
                ),
            ]),
        ),
    ]));
    let _ = server.handle_message(&init_req);
    assert_eq!(server.depot_dir(), Some(depot.as_path()));

    let open_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(&app_uri)),
                    ("languageId", Json::s("shulni")),
                    ("version", Json::Number(1)),
                    ("text", Json::s(app_src)),
                ]),
            )]),
        ),
    ]));
    let open_diag = json::parse_json(&server.handle_message(&open_req)[0])?;
    let diags = open_diag
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing diagnostics")?;
    assert!(diags.is_empty(), "expected zero diagnostics, got {diags:?}");

    // 1. definition jumps strictly into the offline depot.
    let def_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(2)),
        ("method", Json::s("textDocument/definition")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(&app_uri))])),
                (
                    "position",
                    Json::obj([("line", Json::Number(3)), ("character", Json::Number(6))]),
                ),
            ]),
        ),
    ]));
    let def_resp = json::parse_json(&server.handle_message(&def_req)[0])?;
    assert_eq!(
        def_resp
            .get("result")
            .and_then(|r| r.get("uri"))
            .and_then(Json::as_str),
        Some(dep_uri.as_str())
    );

    // 2. workspace/symbol finds `twice` inside the offline depot.
    let ws_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(3)),
        ("method", Json::s("workspace/symbol")),
        ("params", Json::obj([("query", Json::s("twice"))])),
    ]));
    let ws_resp = json::parse_json(&server.handle_message(&ws_req)[0])?;
    let syms = ws_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing workspace symbols")?;
    assert!(syms.iter().any(|s| {
        s.get("name").and_then(Json::as_str) == Some("twice")
            && s.get("location")
                .and_then(|l| l.get("uri"))
                .and_then(Json::as_str)
                == Some(dep_uri.as_str())
    }));

    // 3. signatureHelp resolves callee signature from offline depot.
    let sig_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(4)),
        ("method", Json::s("textDocument/signatureHelp")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(&app_uri))])),
                (
                    "position",
                    Json::obj([("line", Json::Number(3)), ("character", Json::Number(10))]),
                ),
            ]),
        ),
    ]));
    let sig_resp = json::parse_json(&server.handle_message(&sig_req)[0])?;
    let sig_label = sig_resp
        .get("result")
        .and_then(|r| r.get("signatures"))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|s| s.get("label"))
        .and_then(Json::as_str)
        .unwrap_or("");
    assert!(
        sig_label.contains("fn twice(x: U64) -> U64"),
        "unexpected signatureHelp label: {sig_label}"
    );

    // 4. references includes both depot declaration and consumer call/use.
    let ref_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(5)),
        ("method", Json::s("textDocument/references")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(&app_uri))])),
                (
                    "position",
                    Json::obj([("line", Json::Number(3)), ("character", Json::Number(6))]),
                ),
                (
                    "context",
                    Json::obj([("includeDeclaration", Json::Bool(true))]),
                ),
            ]),
        ),
    ]));
    let ref_resp = json::parse_json(&server.handle_message(&ref_req)[0])?;
    let ref_locs = ref_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing references array")?;
    assert!(
        ref_locs
            .iter()
            .any(|l| { l.get("uri").and_then(Json::as_str) == Some(dep_uri.as_str()) })
    );
    assert!(
        ref_locs
            .iter()
            .any(|l| { l.get("uri").and_then(Json::as_str) == Some(app_uri.as_str()) })
    );

    // 5. rename refuses to mutate symbol defined in immutable offline depot.
    let ren_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(6)),
        ("method", Json::s("textDocument/rename")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(&app_uri))])),
                (
                    "position",
                    Json::obj([("line", Json::Number(3)), ("character", Json::Number(6))]),
                ),
                ("newName", Json::s("double_val")),
            ]),
        ),
    ]));
    let ren_resp = json::parse_json(&server.handle_message(&ren_req)[0])?;
    let ren_err = ren_resp
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(Json::as_str)
        .unwrap_or("");
    assert!(
        ren_err.contains("immutable offline depot"),
        "expected immutable depot rename rejection, got: {ren_resp:?}"
    );

    // 6. 1-byte tamper in depot surfaces DEPOT_TAMPER on active file.
    fs::write(
        dep_dir.join("src/lib.sn"),
        "pub fn twice(x: U64) -> U64 ! {} {\n    x * 3\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let tamper_diag = json::parse_json(&server.handle_message(&open_req)[0])?;
    let tamper_arr = tamper_diag
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing tamper diagnostics")?;
    assert!(
        tamper_arr
            .iter()
            .any(|d| { d.get("code").and_then(Json::as_str) == Some("DEPOT_TAMPER") }),
        "expected DEPOT_TAMPER, got: {tamper_arr:?}"
    );

    // 7. mcu_ready=false surfaces DEPOT_NOT_MCU_READY under rp2350 profile.
    fs::write(dep_dir.join("src/lib.sn"), dep_src).map_err(|e| e.to_string())?;
    write_depot_yaml(false)?;
    let mut mcu_server = LspServer::with_depot(TargetProfile::McuStaticVault, Some(depot.clone()));
    let mcu_diag = json::parse_json(&mcu_server.handle_message(&open_req)[0])?;
    let mcu_arr = mcu_diag
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing mcu diagnostics")?;
    assert!(
        mcu_arr
            .iter()
            .any(|d| { d.get("code").and_then(Json::as_str) == Some("DEPOT_NOT_MCU_READY") }),
        "expected DEPOT_NOT_MCU_READY, got: {mcu_arr:?}"
    );

    // 8. stdio binary accepts --depot <dir> and returns cross-depot definition URI.
    write_depot_yaml(true)?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_sn-lsp"))
        .args(["--depot", &depot.display().to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn sn-lsp: {e}"))?;
    let mut input = Vec::new();
    let stdio_init = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([("rootUri", Json::s(&app_root_uri))])),
    ]));
    let stdio_shutdown = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(3)),
        ("method", Json::s("shutdown")),
    ]));
    let stdio_exit = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("exit")),
    ]));
    for msg in [
        &stdio_init,
        &open_req,
        &def_req,
        &stdio_shutdown,
        &stdio_exit,
    ] {
        input.extend_from_slice(format!("Content-Length: {}\r\n\r\n{msg}", msg.len()).as_bytes());
    }
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write as _;
        stdin.write_all(&input).map_err(|e| e.to_string())?;
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    assert_eq!(output.status.code(), Some(0));
    let out_text = String::from_utf8_lossy(&output.stdout);
    assert!(
        out_text.contains(&dep_uri),
        "expected dep URI {dep_uri} in sn-lsp --depot stdout: {out_text}"
    );

    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn lsp_incremental_utf16_did_change_and_content_hash_cache_skip() -> Result<(), String> {
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    // Explicitly omit positionEncodings so server negotiates default UTF-16.
    let init_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([("capabilities", Json::obj([]))])),
    ]));
    let init_resp = json::parse_json(&server.handle_message(&init_req)[0])?;
    let caps = init_resp
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .ok_or("missing capabilities")?;
    assert_eq!(
        caps.get("positionEncoding").and_then(Json::as_str),
        Some("utf-16")
    );
    assert_eq!(
        caps.get("textDocumentSync")
            .and_then(|s| s.get("change"))
            .and_then(Json::as_i64),
        Some(2)
    );

    let uri = "file:///workspace/utf16_crlf.sn";
    let initial = "// 😀 ok\r\npub fn add(x: U32) -> U32 ! {} {\r\n    x + 1\r\n}\r\n";
    let open = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("languageId", Json::s("shulni")),
                    ("version", Json::Number(1)),
                    ("text", Json::s(initial)),
                ]),
            )]),
        ),
    ]));
    let open_diag = json::parse_json(&server.handle_message(&open)[0])?;
    assert!(
        open_diag
            .get("params")
            .and_then(|p| p.get("diagnostics"))
            .and_then(Json::as_array)
            .is_some_and(|a| a.is_empty())
    );
    assert_eq!(server.analysis_runs(), 1);

    // Multi-change incremental edit:
    // 1) Replace "ok" after emoji "😀" (UTF-16 col 6..8 on line 0: "// " = 3, "😀" = 2, " " = 1).
    // 2) Change `x + 1` to `x + 2` on line 2 (col 8..9).
    let change_ok = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didChange")),
        (
            "params",
            Json::obj([
                (
                    "textDocument",
                    Json::obj([("uri", Json::s(uri)), ("version", Json::Number(2))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![
                        Json::obj([
                            (
                                "range",
                                Json::obj([
                                    (
                                        "start",
                                        Json::obj([
                                            ("line", Json::Number(0)),
                                            ("character", Json::Number(6)),
                                        ]),
                                    ),
                                    (
                                        "end",
                                        Json::obj([
                                            ("line", Json::Number(0)),
                                            ("character", Json::Number(8)),
                                        ]),
                                    ),
                                ]),
                            ),
                            ("text", Json::s("v2")),
                        ]),
                        Json::obj([
                            (
                                "range",
                                Json::obj([
                                    (
                                        "start",
                                        Json::obj([
                                            ("line", Json::Number(2)),
                                            ("character", Json::Number(8)),
                                        ]),
                                    ),
                                    (
                                        "end",
                                        Json::obj([
                                            ("line", Json::Number(2)),
                                            ("character", Json::Number(9)),
                                        ]),
                                    ),
                                ]),
                            ),
                            ("text", Json::s("2")),
                        ]),
                    ]),
                ),
            ]),
        ),
    ]));
    let ch_diag = json::parse_json(&server.handle_message(&change_ok)[0])?;
    assert!(
        ch_diag
            .get("params")
            .and_then(|p| p.get("diagnostics"))
            .and_then(Json::as_array)
            .is_some_and(|a| a.is_empty()),
        "expected zero diagnostics after valid UTF-16/CRLF incremental edit, got {ch_diag:?}"
    );
    assert_eq!(server.analysis_runs(), 2);

    // No-op didChange (replacing "2" with "2") must skip re-analysis.
    let noop_change = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didChange")),
        (
            "params",
            Json::obj([
                (
                    "textDocument",
                    Json::obj([("uri", Json::s(uri)), ("version", Json::Number(3))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![Json::obj([
                        (
                            "range",
                            Json::obj([
                                (
                                    "start",
                                    Json::obj([
                                        ("line", Json::Number(2)),
                                        ("character", Json::Number(8)),
                                    ]),
                                ),
                                (
                                    "end",
                                    Json::obj([
                                        ("line", Json::Number(2)),
                                        ("character", Json::Number(9)),
                                    ]),
                                ),
                            ]),
                        ),
                        ("text", Json::s("2")),
                    ])]),
                ),
            ]),
        ),
    ]));
    let noop_resp = json::parse_json(&server.handle_message(&noop_change)[0])?;
    assert_eq!(
        noop_resp
            .get("params")
            .and_then(|p| p.get("version"))
            .and_then(Json::as_i64),
        Some(3)
    );
    assert_eq!(server.analysis_runs(), 2);

    // No-op didSave with identical text must also skip re-analysis.
    let updated = "// 😀 v2\r\npub fn add(x: U32) -> U32 ! {} {\r\n    x + 2\r\n}\r\n";
    let noop_save = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didSave")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(uri))])),
                ("text", Json::s(updated)),
            ]),
        ),
    ]));
    let _ = server.handle_message(&noop_save);
    assert_eq!(server.analysis_runs(), 2);

    // Formatting returns canonical output confirming UTF-16 edits hit the exact bytes.
    let fmt_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(2)),
        ("method", Json::s("textDocument/formatting")),
        (
            "params",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
        ),
    ]));
    let fmt_resp = json::parse_json(&server.handle_message(&fmt_req)[0])?;
    let formatted = fmt_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|e| e.get("newText"))
        .and_then(Json::as_str)
        .ok_or("missing formatting output")?;
    assert!(
        formatted.contains("x + 2"),
        "expected formatted buffer to contain 'x + 2', got: {formatted}"
    );
    Ok(())
}

#[test]
fn lsp_dirty_package_overlay_and_cross_file_invalidation() -> Result<(), String> {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    // Part A: Dirty in-memory edit to stdlib/sharbh-core/src/srxd.sn resolves package imports.
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;
    let srxd_path = repo_root.join("stdlib/sharbh-core/src/srxd.sn");
    let srxd_src = fs::read_to_string(&srxd_path).map_err(|e| format!("read srxd.sn: {e}"))?;
    let srxd_uri = sn_lsp::workspace::path_to_file_uri(&srxd_path);
    let root_uri = sn_lsp::workspace::path_to_file_uri(repo_root);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let init_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([
                ("rootUri", Json::s(&root_uri)),
                ("capabilities", Json::obj([])),
            ]),
        ),
    ]));
    let _ = server.handle_message(&init_req);

    // Dirty comment edit must NOT fall back to single-file checking or emit false import errors.
    let dirty_comment = format!("{srxd_src}// unsaved edit\n");
    let open_srxd = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(&srxd_uri)),
                    ("languageId", Json::s("shulni")),
                    ("version", Json::Number(1)),
                    ("text", Json::s(&dirty_comment)),
                ]),
            )]),
        ),
    ]));
    let comment_diag = json::parse_json(&server.handle_message(&open_srxd)[0])?;
    let comment_diags = comment_diag
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing srxd diagnostics")?;
    assert!(
        comment_diags.is_empty(),
        "dirty srxd.sn overlay should have zero diagnostics, got: {comment_diags:?}"
    );

    // Dirty @no_trap violation inside srxd.sn must surface via package overlay checking.
    let dirty_notrap =
        srxd_src.replace("requires idx < 16 else Err(DaemonError::StaleSession) ", "");
    assert_ne!(dirty_notrap, srxd_src, "expected guard clause in srxd.sn");
    let change_bad = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didChange")),
        (
            "params",
            Json::obj([
                (
                    "textDocument",
                    Json::obj([("uri", Json::s(&srxd_uri)), ("version", Json::Number(2))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![Json::obj([("text", Json::s(&dirty_notrap))])]),
                ),
            ]),
        ),
    ]));
    let bad_diag = json::parse_json(&server.handle_message(&change_bad)[0])?;
    let bad_diags = bad_diag
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing srxd bad diagnostics")?;
    assert!(
        !bad_diags.is_empty(),
        "expected @no_trap diagnostic on dirty srxd.sn overlay"
    );

    // Reverting dirty buffer clears diagnostics cleanly.
    let change_clean = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didChange")),
        (
            "params",
            Json::obj([
                (
                    "textDocument",
                    Json::obj([("uri", Json::s(&srxd_uri)), ("version", Json::Number(3))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![Json::obj([("text", Json::s(&srxd_src))])]),
                ),
            ]),
        ),
    ]));
    let clean_diag = json::parse_json(&server.handle_message(&change_clean)[0])?;
    let clean_diags = clean_diag
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing srxd clean diagnostics")?;
    assert!(
        clean_diags.is_empty(),
        "expected zero diagnostics after reverting srxd.sn, got: {clean_diags:?}"
    );

    // Part B: Temp 2-module package verifies cross-file invalidation and didClose revert.
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pkg_dir =
        std::env::temp_dir().join(format!("sn-lsp-overlay-{}-{nanos}", std::process::id()));
    let src_dir = pkg_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    fs::write(
        pkg_dir.join("sn.toml"),
        "[package]\nname = \"overlay_demo\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    let helper_src = "pub fn compute(x: U64) -> U64 ! {} {\n    x + 1\n}\n";
    let lib_src = "use helper::compute\npub fn run(x: U64) -> U64 ! {} {\n    compute(x)\n}\n";
    let helper_path = src_dir.join("helper.sn");
    let lib_path = src_dir.join("lib.sn");
    fs::write(&helper_path, helper_src).map_err(|e| e.to_string())?;
    fs::write(&lib_path, lib_src).map_err(|e| e.to_string())?;

    let helper_uri = sn_lsp::workspace::path_to_file_uri(&helper_path);
    let lib_uri = sn_lsp::workspace::path_to_file_uri(&lib_path);
    let pkg_root_uri = sn_lsp::workspace::path_to_file_uri(&pkg_dir);

    let mut pkg_server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = pkg_server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([("rootUri", Json::s(&pkg_root_uri))])),
    ])));

    for (uri, text) in [(&lib_uri, lib_src), (&helper_uri, helper_src)] {
        let open = json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("languageId", Json::s("shulni")),
                        ("version", Json::Number(1)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ]));
        let notifs = pkg_server.handle_message(&open);
        for raw in notifs {
            let parsed = json::parse_json(&raw)?;
            let arr = parsed
                .get("params")
                .and_then(|p| p.get("diagnostics"))
                .and_then(Json::as_array)
                .ok_or("missing diagnostics")?;
            assert!(
                arr.is_empty(),
                "expected clean initial package open, got: {arr:?}"
            );
        }
    }

    // Dirty helper.sn signature change must invalidate open sibling lib.sn.
    let broken_helper = "pub fn compute(x: U64, y: U64) -> U64 ! {} {\n    x + y\n}\n";
    let change_helper = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didChange")),
        (
            "params",
            Json::obj([
                (
                    "textDocument",
                    Json::obj([("uri", Json::s(&helper_uri)), ("version", Json::Number(2))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![Json::obj([("text", Json::s(broken_helper))])]),
                ),
            ]),
        ),
    ]));
    let notifs = pkg_server.handle_message(&change_helper);
    let lib_notif = notifs
        .iter()
        .filter_map(|raw| json::parse_json(raw).ok())
        .find(|m| {
            m.get("params")
                .and_then(|p| p.get("uri"))
                .and_then(Json::as_str)
                == Some(lib_uri.as_str())
        })
        .ok_or("expected sibling publishDiagnostics for lib.sn")?;
    let lib_diags = lib_notif
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing lib.sn diagnostics")?;
    assert!(
        !lib_diags.is_empty(),
        "expected cross-file error on lib.sn after dirty helper.sn signature edit"
    );

    // Closing dirty helper.sn reverts overlay to disk and clears lib.sn diagnostics.
    let close_helper = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didClose")),
        (
            "params",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(&helper_uri))]))]),
        ),
    ]));
    let close_notifs = pkg_server.handle_message(&close_helper);
    let lib_reverted = close_notifs
        .iter()
        .filter_map(|raw| json::parse_json(raw).ok())
        .find(|m| {
            m.get("params")
                .and_then(|p| p.get("uri"))
                .and_then(Json::as_str)
                == Some(lib_uri.as_str())
        })
        .ok_or("expected sibling publishDiagnostics for lib.sn on helper didClose")?;
    let lib_reverted_diags = lib_reverted
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing reverted lib.sn diagnostics")?;
    assert!(
        lib_reverted_diags.is_empty(),
        "expected lib.sn diagnostics to clear after closing dirty helper.sn, got: {lib_reverted_diags:?}"
    );

    let _ = fs::remove_dir_all(&pkg_dir);
    Ok(())
}

#[test]
fn lsp_multifile_type_definition_and_call_hierarchy() -> Result<(), String> {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pkg_dir = std::env::temp_dir().join(format!("sn-lsp-ch-td-{}-{nanos}", std::process::id()));
    let src_dir = pkg_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    fs::write(
        pkg_dir.join("sn.toml"),
        "[package]\nname = \"ch_demo\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;

    let types_path = src_dir.join("types.sn");
    let types_src = "\
pub enum Mode {
    Fast,
    Safe,
}

pub struct Config {
    mode: Mode,
    limit: U32,
}
";
    let helper_path = src_dir.join("helper.sn");
    let helper_src = "\
use types::Config
use types::Mode

extern fn log_event(code: U32) -> U32 ! {Io}

@no_trap
pub fn make_cfg(flag: Bool) -> Config ! {} {
    if flag {
        Config { mode: Mode::Fast, limit: 10 }
    } else {
        Config { mode: Mode::Safe, limit: 5 }
    }
}

pub fn compute(c: &Config) -> U32 ! {Io} {
    let _ev = log_event(c.limit)
    c.limit + 1
}
";
    let lib_path = src_dir.join("lib.sn");
    let lib_src = "\
use types::Config
use helper::make_cfg
use helper::compute as run_compute

pub fn driver(p: &Config, flag: Bool) -> U32 ! {Io} {
    let x = make_cfg(flag)
    let y = Config { mode: x.mode, limit: 3 }
    let z: Config = y
    let _m = x.mode
    let _n: U64 = 1
    run_compute(&z) + run_compute(p)
}
";
    fs::write(&types_path, types_src).map_err(|e| e.to_string())?;
    fs::write(&helper_path, helper_src).map_err(|e| e.to_string())?;
    fs::write(&lib_path, lib_src).map_err(|e| e.to_string())?;

    let types_uri = sn_lsp::workspace::path_to_file_uri(&types_path);
    let helper_uri = sn_lsp::workspace::path_to_file_uri(&helper_path);
    let lib_uri = sn_lsp::workspace::path_to_file_uri(&lib_path);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let init = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([
                (
                    "rootUri",
                    Json::s(sn_lsp::workspace::path_to_file_uri(&pkg_dir)),
                ),
                ("capabilities", Json::obj([])),
            ]),
        ),
    ]));
    server.handle_message(&init);

    for (uri, text) in [
        (&types_uri, types_src),
        (&helper_uri, helper_src),
        (&lib_uri, lib_src),
    ] {
        let open_msg = json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("version", Json::Number(1)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ]));
        server.handle_message(&open_msg);
    }

    let type_def =
        |srv: &mut LspServer, id: i64, uri: &str, line: i64, col: i64| -> Result<Json, String> {
            let req = json::to_json_string(&Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("id", Json::Number(id)),
                ("method", Json::s("textDocument/typeDefinition")),
                (
                    "params",
                    Json::obj([
                        ("textDocument", Json::obj([("uri", Json::s(uri))])),
                        (
                            "position",
                            Json::obj([
                                ("line", Json::Number(line)),
                                ("character", Json::Number(col)),
                            ]),
                        ),
                    ]),
                ),
            ]));
            let out = srv.handle_message(&req);
            let resp = json::parse_json(out.first().ok_or("missing typeDefinition response")?)?;
            Ok(resp.get("result").cloned().unwrap_or(Json::Null))
        };

    // Parameter `p` -> `Config` in types.sn (line 5).
    let td_p = type_def(&mut server, 2, &lib_uri, 4, 14)?;
    assert_eq!(
        td_p.get("uri").and_then(Json::as_str),
        Some(types_uri.as_str())
    );
    assert_eq!(
        td_p.get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Json::as_i64),
        Some(5)
    );

    // Inferred `let x = make_cfg(flag)` -> `Config`.
    let td_x = type_def(&mut server, 3, &lib_uri, 5, 8)?;
    assert_eq!(
        td_x.get("uri").and_then(Json::as_str),
        Some(types_uri.as_str())
    );
    assert_eq!(
        td_x.get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Json::as_i64),
        Some(5)
    );

    // Inferred `let y = Config { ... }` -> `Config`.
    let td_y = type_def(&mut server, 4, &lib_uri, 6, 8)?;
    assert_eq!(
        td_y.get("uri").and_then(Json::as_str),
        Some(types_uri.as_str())
    );
    assert_eq!(
        td_y.get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Json::as_i64),
        Some(5)
    );

    // Typed `let z: Config = y` -> `Config`.
    let td_z = type_def(&mut server, 5, &lib_uri, 7, 8)?;
    assert_eq!(
        td_z.get("uri").and_then(Json::as_str),
        Some(types_uri.as_str())
    );

    // Field access `x.mode` -> `Mode` in types.sn (line 0).
    let td_mode = type_def(&mut server, 6, &lib_uri, 8, 15)?;
    assert_eq!(
        td_mode.get("uri").and_then(Json::as_str),
        Some(types_uri.as_str())
    );
    assert_eq!(
        td_mode
            .get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Json::as_i64),
        Some(0)
    );

    // Function return type on `make_cfg` -> `Config`.
    let td_fn = type_def(&mut server, 7, &lib_uri, 5, 14)?;
    assert_eq!(
        td_fn.get("uri").and_then(Json::as_str),
        Some(types_uri.as_str())
    );

    // Primitive `U64` and `Bool` return `null`.
    assert_eq!(type_def(&mut server, 8, &lib_uri, 9, 12)?, Json::Null);
    assert_eq!(type_def(&mut server, 9, &lib_uri, 4, 32)?, Json::Null);

    // Prepare callHierarchy on aliased call site `run_compute` -> resolves to `helper::compute`.
    let prep_alias = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(10)),
        ("method", Json::s("textDocument/prepareCallHierarchy")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(&lib_uri))])),
                (
                    "position",
                    Json::obj([("line", Json::Number(10)), ("character", Json::Number(6))]),
                ),
            ]),
        ),
    ]));
    let prep_resp = json::parse_json(&server.handle_message(&prep_alias)[0])?;
    let compute_item = prep_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .cloned()
        .ok_or("expected prepareCallHierarchy item for run_compute")?;
    assert_eq!(
        compute_item.get("name").and_then(Json::as_str),
        Some("compute")
    );
    assert_eq!(
        compute_item.get("uri").and_then(Json::as_str),
        Some(helper_uri.as_str())
    );
    assert_eq!(
        compute_item.get("detail").and_then(Json::as_str),
        Some("! {Io}")
    );

    // Incoming calls for `helper::compute` must find `lib::driver` with 2 `fromRanges`.
    let inc_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(11)),
        ("method", Json::s("callHierarchy/incomingCalls")),
        ("params", Json::obj([("item", compute_item.clone())])),
    ]));
    let inc_resp = json::parse_json(&server.handle_message(&inc_req)[0])?;
    let inc_arr = inc_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing incomingCalls")?;
    assert_eq!(inc_arr.len(), 1);
    assert_eq!(
        inc_arr[0]
            .get("from")
            .and_then(|f| f.get("name"))
            .and_then(Json::as_str),
        Some("driver")
    );
    assert_eq!(
        inc_arr[0]
            .get("fromRanges")
            .and_then(Json::as_array)
            .map(|r| r.len()),
        Some(2)
    );

    // Outgoing calls for `helper::compute` must find `extern fn log_event`.
    let out_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(12)),
        ("method", Json::s("callHierarchy/outgoingCalls")),
        ("params", Json::obj([("item", compute_item)])),
    ]));
    let out_resp = json::parse_json(&server.handle_message(&out_req)[0])?;
    let out_arr = out_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing outgoingCalls")?;
    assert_eq!(out_arr.len(), 1);
    let log_item = out_arr[0]
        .get("to")
        .cloned()
        .ok_or("missing outgoing target")?;
    assert_eq!(
        log_item.get("name").and_then(Json::as_str),
        Some("log_event")
    );
    assert_eq!(
        log_item.get("detail").and_then(Json::as_str),
        Some("extern ! {Io}")
    );

    // Outgoing calls for `extern fn` returns `[]`.
    let ext_out_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(13)),
        ("method", Json::s("callHierarchy/outgoingCalls")),
        ("params", Json::obj([("item", log_item)])),
    ]));
    let ext_out_resp = json::parse_json(&server.handle_message(&ext_out_req)[0])?;
    assert_eq!(
        ext_out_resp
            .get("result")
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(0)
    );

    // Prepare on `@no_trap pub fn make_cfg` verifies detail contains `@no_trap` and selectionRange is inside range.
    let prep_mk = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(14)),
        ("method", Json::s("textDocument/prepareCallHierarchy")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(&helper_uri))])),
                (
                    "position",
                    Json::obj([("line", Json::Number(6)), ("character", Json::Number(8))]),
                ),
            ]),
        ),
    ]));
    let prep_mk_resp = json::parse_json(&server.handle_message(&prep_mk)[0])?;
    let mk_item = prep_mk_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .ok_or("expected make_cfg item")?;
    assert_eq!(
        mk_item.get("detail").and_then(Json::as_str),
        Some("@no_trap ! {}")
    );
    let r_start_line = mk_item
        .get("range")
        .and_then(|r| r.get("start"))
        .and_then(|s| s.get("line"))
        .and_then(Json::as_i64);
    let r_end_line = mk_item
        .get("range")
        .and_then(|r| r.get("end"))
        .and_then(|s| s.get("line"))
        .and_then(Json::as_i64);
    let s_line = mk_item
        .get("selectionRange")
        .and_then(|r| r.get("start"))
        .and_then(|s| s.get("line"))
        .and_then(Json::as_i64);
    assert!(r_start_line <= s_line && s_line <= r_end_line);

    // Out-of-workspace URI must be ignored safely (returns []).
    let evil_item = Json::obj([
        ("name", Json::s("root")),
        ("kind", Json::Number(12)),
        ("uri", Json::s("file:///etc/passwd")),
        (
            "data",
            Json::obj([
                ("uri", Json::s("file:///etc/passwd")),
                ("name", Json::s("root")),
            ]),
        ),
    ]);
    for method in ["callHierarchy/incomingCalls", "callHierarchy/outgoingCalls"] {
        let req = json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(15)),
            ("method", Json::s(method)),
            ("params", Json::obj([("item", evil_item.clone())])),
        ]));
        let resp = json::parse_json(&server.handle_message(&req)[0])?;
        assert_eq!(
            resp.get("result").and_then(Json::as_array).map(|a| a.len()),
            Some(0)
        );
    }

    let _ = fs::remove_dir_all(&pkg_dir);
    Ok(())
}

#[test]
fn lsp_multifile_implementation_and_selection_range() -> Result<(), String> {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pkg_dir =
        std::env::temp_dir().join(format!("sn-lsp-impl-sr-{}-{nanos}", std::process::id()));
    let src_dir = pkg_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    fs::write(
        pkg_dir.join("sn.toml"),
        "[package]\nname = \"impl_demo\"\nversion = \"0.1.0\"\nentry = \"src/impl_a.sn\"\n",
    )
    .map_err(|e| e.to_string())?;

    let iface_path = src_dir.join("iface.sn");
    let iface_src = "\
pub interface Hasher {
    fn finish(self_val: U64) -> U64 ! {}
}
";
    let impl_a_path = src_dir.join("impl_a.sn");
    let impl_a_src = "\
use iface::Hasher

pub struct FastHash {
    seed: U64,
}

impl Hasher for FastHash {
    pub fn finish(self_val: U64) -> U64 ! {} {
        let out = self_val + 1
        out
    }
}

pub fn run(h: FastHash) -> U64 ! {} {
    let x = (h.seed + (2 + 3))
    x
}
";
    let impl_b_path = src_dir.join("impl_b.sn");
    let impl_b_src = "\
use iface::Hasher as H

pub struct SafeHash {
    seed: U64,
}

impl H for SafeHash {
    pub fn finish(self_val: U64) -> U64 ! {} {
        self_val + 7
    }
}
";
    fs::write(&iface_path, iface_src).map_err(|e| e.to_string())?;
    fs::write(&impl_a_path, impl_a_src).map_err(|e| e.to_string())?;
    fs::write(&impl_b_path, impl_b_src).map_err(|e| e.to_string())?;

    let iface_uri = sn_lsp::workspace::path_to_file_uri(&iface_path);
    let impl_a_uri = sn_lsp::workspace::path_to_file_uri(&impl_a_path);
    let impl_b_uri = sn_lsp::workspace::path_to_file_uri(&impl_b_path);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let init = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([
                (
                    "rootUri",
                    Json::s(sn_lsp::workspace::path_to_file_uri(&pkg_dir)),
                ),
                ("capabilities", Json::obj([])),
            ]),
        ),
    ]));
    server.handle_message(&init);
    for (uri, text) in [
        (&iface_uri, iface_src),
        (&impl_a_uri, impl_a_src),
        (&impl_b_uri, impl_b_src),
    ] {
        let open_msg = json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("version", Json::Number(1)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ]));
        server.handle_message(&open_msg);
    }

    let get_impls = |srv: &mut LspServer,
                     id: i64,
                     uri: &str,
                     line: i64,
                     col: i64|
     -> Result<Vec<Json>, String> {
        let req = json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(id)),
            ("method", Json::s("textDocument/implementation")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    (
                        "position",
                        Json::obj([
                            ("line", Json::Number(line)),
                            ("character", Json::Number(col)),
                        ]),
                    ),
                ]),
            ),
        ]));
        let resp = json::parse_json(&srv.handle_message(&req)[0])?;
        Ok(resp
            .get("result")
            .and_then(Json::as_array)
            .unwrap_or(&[])
            .to_vec())
    };

    // 1. On `interface Hasher` -> finds both `impl` blocks across files (including alias `H`).
    let iface_impls = get_impls(&mut server, 2, &iface_uri, 0, 15)?;
    let iface_uris: Vec<&str> = iface_impls
        .iter()
        .filter_map(|l| l.get("uri").and_then(Json::as_str))
        .collect();
    assert!(
        iface_uris.contains(&impl_a_uri.as_str()) && iface_uris.contains(&impl_b_uri.as_str()),
        "expected both impl_a and impl_b, got {iface_uris:?}"
    );

    // 2. On interface method `finish` -> finds both `impl` `finish` methods.
    let meth_impls = get_impls(&mut server, 3, &iface_uri, 1, 8)?;
    assert_eq!(meth_impls.len(), 2);

    // 3. On `struct FastHash` -> finds `impl Hasher for FastHash` in impl_a.sn.
    let struct_impls = get_impls(&mut server, 4, &impl_a_uri, 2, 13)?;
    assert_eq!(struct_impls.len(), 1);
    assert_eq!(
        struct_impls[0].get("uri").and_then(Json::as_str),
        Some(impl_a_uri.as_str())
    );

    // 4. On `impl` method `finish` -> finds sibling `impl` methods across files.
    let sib_impls = get_impls(&mut server, 5, &impl_a_uri, 7, 12)?;
    assert_eq!(sib_impls.len(), 2);

    // 5. `textDocument/selectionRange` with 2 positions returns 2 strictly nested chains.
    let sr_req = json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(6)),
        ("method", Json::s("textDocument/selectionRange")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(&impl_a_uri))])),
                (
                    "positions",
                    Json::Array(vec![
                        Json::obj([("line", Json::Number(14)), ("character", Json::Number(20))]),
                        Json::obj([("line", Json::Number(8)), ("character", Json::Number(13))]),
                    ]),
                ),
            ]),
        ),
    ]));
    let sr_resp = json::parse_json(&server.handle_message(&sr_req)[0])?;
    let sr_arr = sr_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing selectionRange array")?;
    assert_eq!(sr_arr.len(), 2);

    let parse_r = |obj: &Json| -> Option<(i64, i64, i64, i64)> {
        let r = obj.get("range")?;
        let s = r.get("start")?;
        let e = r.get("end")?;
        Some((
            s.get("line")?.as_i64()?,
            s.get("character")?.as_i64()?,
            e.get("line")?.as_i64()?,
            e.get("character")?.as_i64()?,
        ))
    };
    let mut cur = &sr_arr[0];
    let mut depth = 1usize;
    while let Some(parent) = cur.get("parent") {
        let cr = parse_r(cur).ok_or("bad child range")?;
        let pr = parse_r(parent).ok_or("bad parent range")?;
        assert!(
            pr != cr && (pr.0, pr.1) <= (cr.0, cr.1) && (cr.2, cr.3) <= (pr.2, pr.3),
            "parent {pr:?} does not strictly contain child {cr:?}"
        );
        cur = parent;
        depth += 1;
    }
    assert!(
        depth >= 4,
        "expected nested selectionRange depth >= 4, got {depth}"
    );

    let _ = fs::remove_dir_all(&pkg_dir);
    Ok(())
}

#[test]
fn lsp_multifile_document_link_and_code_lens() -> Result<(), String> {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pkg_dir = std::env::temp_dir().join(format!("sn-lsp-dl-cl-{}-{nanos}", std::process::id()));
    let src_dir = pkg_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    fs::write(
        pkg_dir.join("sn.toml"),
        "[package]\nname = \"dl_demo\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;

    let types_path = src_dir.join("types.sn");
    let types_src = "\
pub struct Config {
    limit: U32,
}

pub interface Hasher {
    fn finish(x: U32) -> U32 ! {}
}
";
    let helper_path = src_dir.join("helper.sn");
    let helper_src = "\
use types::Config
use types::Hasher

impl Hasher for Config {
    pub fn finish(x: U32) -> U32 ! {} {
        x + 1
    }
}

pub fn compute(c: &Config) -> U32 ! {} {
    c.limit + 1
}

fn unused_helper() -> U32 ! {} {
    0
}
";
    let lib_path = src_dir.join("lib.sn");
    let lib_src = "\
use types::Config
use helper::compute as run_compute
use missing_mod::nope

pub fn entry(c: &Config) -> U32 ! {} {
    run_compute(c)
}
";
    let impl2_path = src_dir.join("impl2.sn");
    let impl2_src = "\
use types::Hasher

pub struct Alt {
    v: U32,
}

impl Hasher for Alt {
    pub fn finish(x: U32) -> U32 ! {} {
        x + 2
    }
}
";
    for (p, s) in [
        (&types_path, types_src),
        (&helper_path, helper_src),
        (&lib_path, lib_src),
        (&impl2_path, impl2_src),
    ] {
        fs::write(p, s).map_err(|e| e.to_string())?;
    }

    let types_uri = sn_lsp::workspace::path_to_file_uri(&types_path);
    let helper_uri = sn_lsp::workspace::path_to_file_uri(&helper_path);
    let lib_uri = sn_lsp::workspace::path_to_file_uri(&lib_path);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([
                (
                    "rootUri",
                    Json::s(sn_lsp::workspace::path_to_file_uri(&pkg_dir)),
                ),
                ("capabilities", Json::obj([])),
            ]),
        ),
    ])));
    for (uri, text) in [
        (&types_uri, types_src),
        (&helper_uri, helper_src),
        (&lib_uri, lib_src),
    ] {
        server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("version", Json::Number(1)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ])));
    }

    // documentLink on lib.sn returns links for types.sn and helper.sn only (skips missing_mod).
    let dl_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(2)),
            ("method", Json::s("textDocument/documentLink")),
            (
                "params",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(&lib_uri))]))]),
            ),
        ])))[0],
    )?;
    let links = dl_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing documentLink array")?;
    assert_eq!(links.len(), 2);
    assert_eq!(
        links[0].get("target").and_then(Json::as_str),
        Some(types_uri.as_str())
    );
    assert_eq!(
        links[1].get("target").and_then(Json::as_str),
        Some(helper_uri.as_str())
    );
    assert_eq!(
        links[0]
            .get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("character"))
            .and_then(Json::as_i64),
        Some(4)
    );
    assert_eq!(
        links[0]
            .get("range")
            .and_then(|r| r.get("end"))
            .and_then(|e| e.get("character"))
            .and_then(Json::as_i64),
        Some(17)
    );

    let get_lenses = |srv: &mut LspServer, id: i64, uri: &str| -> Result<Vec<Json>, String> {
        let resp = json::parse_json(
            &srv.handle_message(&json::to_json_string(&Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("id", Json::Number(id)),
                ("method", Json::s("textDocument/codeLens")),
                (
                    "params",
                    Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
                ),
            ])))[0],
        )?;
        Ok(resp
            .get("result")
            .and_then(Json::as_array)
            .unwrap_or(&[])
            .to_vec())
    };
    let titles = |lenses: &[Json]| -> Vec<String> {
        lenses
            .iter()
            .filter_map(|l| l.get("command")?.get("title")?.as_str().map(str::to_owned))
            .collect()
    };

    // codeLens on helper.sn: `compute` has 1 caller (via alias), `unused_helper` has 0 callers.
    let helper_lenses = get_lenses(&mut server, 3, &helper_uri)?;
    let helper_titles = titles(&helper_lenses);
    assert!(
        helper_titles.iter().any(|t| t == "1 caller")
            && helper_titles.iter().any(|t| t == "0 callers"),
        "unexpected helper.sn lenses: {helper_titles:?}"
    );

    // codeLens on types.sn: `Config` has 1 implementation, `Hasher` has 2 implementations.
    let types_lenses = get_lenses(&mut server, 4, &types_uri)?;
    let types_titles = titles(&types_lenses);
    assert!(
        types_titles.iter().any(|t| t == "1 implementation")
            && types_titles.iter().any(|t| t == "2 implementations"),
        "unexpected types.sn lenses: {types_titles:?}"
    );
    let iface_lens = types_lenses
        .iter()
        .find(|l| {
            l.get("command")
                .and_then(|c| c.get("title"))
                .and_then(Json::as_str)
                == Some("2 implementations")
        })
        .ok_or("missing 2 implementations lens")?;
    assert_eq!(
        iface_lens
            .get("command")
            .and_then(|c| c.get("command"))
            .and_then(Json::as_str),
        Some("sn-lsp.showImplementations")
    );

    let _ = fs::remove_dir_all(&pkg_dir);
    Ok(())
}

#[test]
fn lsp_pull_diagnostics_watched_files_and_linked_editing() -> Result<(), String> {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pkg_dir =
        std::env::temp_dir().join(format!("sn-lsp-pd-wf-le-{}-{nanos}", std::process::id()));
    let src_dir = pkg_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    fs::write(
        pkg_dir.join("sn.toml"),
        "[package]\nname = \"pd_demo\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;

    let helper_path = src_dir.join("helper.sn");
    let helper_ok = "pub fn bump(x: U32) -> U32 ! {} { x + 1 }\n";
    let helper_bad = "pub fn bump(x: U32, y: U32) -> U32 ! {} { x + y }\n";
    let lib_path = src_dir.join("lib.sn");
    let lib_src = "\
use helper::bump

pub struct BoxVal {
    val: U32,
}

pub fn first(b: &BoxVal, val: U32) -> U32 ! {} {
    let acc = bump(val) + b.val
    acc + val
}

pub fn second(val: U32) -> U32 ! {} {
    val + 1
}
";
    fs::write(&helper_path, helper_ok).map_err(|e| e.to_string())?;
    fs::write(&lib_path, lib_src).map_err(|e| e.to_string())?;
    let helper_uri = sn_lsp::workspace::path_to_file_uri(&helper_path);
    let lib_uri = sn_lsp::workspace::path_to_file_uri(&lib_path);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([
                (
                    "rootUri",
                    Json::s(sn_lsp::workspace::path_to_file_uri(&pkg_dir)),
                ),
                ("capabilities", Json::obj([])),
            ]),
        ),
    ])));
    server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(&lib_uri)),
                    ("version", Json::Number(1)),
                    ("text", Json::s(lib_src)),
                ]),
            )]),
        ),
    ])));

    // 1. Initial pull diagnostic returns full empty report with resultId.
    let pull1 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(2)),
            ("method", Json::s("textDocument/diagnostic")),
            (
                "params",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(&lib_uri))]))]),
            ),
        ])))[0],
    )?;
    let r1 = pull1.get("result").ok_or("missing pull1 result")?;
    assert_eq!(r1.get("kind").and_then(Json::as_str), Some("full"));
    assert_eq!(
        r1.get("items").and_then(Json::as_array).map(|a| a.len()),
        Some(0)
    );
    let rid1 = r1
        .get("resultId")
        .and_then(Json::as_str)
        .ok_or("missing resultId")?
        .to_owned();

    // 2. Second pull with previousResultId returns unchanged without items.
    let pull2 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(3)),
            ("method", Json::s("textDocument/diagnostic")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(&lib_uri))])),
                    ("previousResultId", Json::s(&rid1)),
                ]),
            ),
        ])))[0],
    )?;
    let r2 = pull2.get("result").ok_or("missing pull2 result")?;
    assert_eq!(r2.get("kind").and_then(Json::as_str), Some("unchanged"));
    assert_eq!(
        r2.get("resultId").and_then(Json::as_str),
        Some(rid1.as_str())
    );
    assert!(r2.get("items").is_none());

    // 3. Unrelated watched file change returns [] and does not re-run analysis.
    let runs_before = server.analysis_runs();
    let noop = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didChangeWatchedFiles")),
        (
            "params",
            Json::obj([(
                "changes",
                Json::Array(vec![Json::obj([
                    (
                        "uri",
                        Json::s(sn_lsp::workspace::path_to_file_uri(
                            &pkg_dir.join("README.md"),
                        )),
                    ),
                    ("type", Json::Number(2)),
                ])]),
            )]),
        ),
    ])));
    assert!(noop.is_empty());
    assert_eq!(server.analysis_runs(), runs_before);

    // 4. Breaking unopened helper.sn on disk + didChangeWatchedFiles refreshes lib.sn and invalidates resultId.
    fs::write(&helper_path, helper_bad).map_err(|e| e.to_string())?;
    let wf_out = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didChangeWatchedFiles")),
        (
            "params",
            Json::obj([(
                "changes",
                Json::Array(vec![Json::obj([
                    ("uri", Json::s(&helper_uri)),
                    ("type", Json::Number(2)),
                ])]),
            )]),
        ),
    ])));
    assert_eq!(wf_out.len(), 1);
    let notif = json::parse_json(&wf_out[0])?;
    let pub_diags = notif
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing watched-file diagnostics")?;
    assert!(
        !pub_diags.is_empty(),
        "expected error after helper.sn arity change"
    );

    let pull3 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(4)),
            ("method", Json::s("textDocument/diagnostic")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(&lib_uri))])),
                    ("previousResultId", Json::s(&rid1)),
                ]),
            ),
        ])))[0],
    )?;
    let r3 = pull3.get("result").ok_or("missing pull3 result")?;
    assert_eq!(r3.get("kind").and_then(Json::as_str), Some("full"));
    assert_ne!(
        r3.get("resultId").and_then(Json::as_str),
        Some(rid1.as_str())
    );
    assert!(
        !r3.get("items")
            .and_then(Json::as_array)
            .unwrap_or(&[])
            .is_empty()
    );

    // 5. linkedEditingRange on param `val` in `first` matches 3 local occurrences (excludes `b.val` and `second`'s `val`).
    let le_ok = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(5)),
            ("method", Json::s("textDocument/linkedEditingRange")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(&lib_uri))])),
                    (
                        "position",
                        Json::obj([("line", Json::Number(6)), ("character", Json::Number(27))]),
                    ),
                ]),
            ),
        ])))[0],
    )?;
    let le_ranges = le_ok
        .get("result")
        .and_then(|r| r.get("ranges"))
        .and_then(Json::as_array)
        .ok_or("missing linkedEditingRange ranges")?;
    assert_eq!(
        le_ranges.len(),
        3,
        "expected param + 2 local uses, got {le_ranges:?}"
    );

    // 6. linkedEditingRange on `.val` field access returns null.
    let le_field = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(6)),
            ("method", Json::s("textDocument/linkedEditingRange")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(&lib_uri))])),
                    (
                        "position",
                        Json::obj([("line", Json::Number(7)), ("character", Json::Number(29))]),
                    ),
                ]),
            ),
        ])))[0],
    )?;
    assert_eq!(le_field.get("result"), Some(&Json::Null));

    // 7. linkedEditingRange on top-level function name returns null.
    let le_fn = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(7)),
            ("method", Json::s("textDocument/linkedEditingRange")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(&lib_uri))])),
                    (
                        "position",
                        Json::obj([("line", Json::Number(6)), ("character", Json::Number(9))]),
                    ),
                ]),
            ),
        ])))[0],
    )?;
    assert_eq!(le_fn.get("result"), Some(&Json::Null));

    let _ = fs::remove_dir_all(&pkg_dir);
    Ok(())
}

#[test]
fn type_hierarchy_prepares_and_navigates_interface_impl_across_workspace() -> Result<(), String> {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pkg_dir = std::env::temp_dir().join(format!("sn-lsp-th-{}-{nanos}", std::process::id()));
    let src_dir = pkg_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    fs::write(
        pkg_dir.join("sn.toml"),
        "[package]\nname = \"th_demo\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n",
    )
    .map_err(|e| e.to_string())?;

    let iface_path = src_dir.join("iface.sn");
    let iface_src = "\
pub interface Measurable {
    fn size(x: U32) -> U32 ! {}
}
";
    let models_path = src_dir.join("models.sn");
    let models_src = "\
use iface::Measurable

pub struct Box {
    w: U32,
}

pub enum Shape {
    Dot,
}

impl Measurable for Box {
    pub fn size(x: U32) -> U32 ! {} {
        x + 1
    }
}

impl Measurable for Shape {
    pub fn size(x: U32) -> U32 ! {} {
        x + 2
    }
}
";
    let main_path = src_dir.join("main.sn");
    let main_src = "\
use iface::Measurable
use models::Box

pub fn run(b: &Box) -> U32 ! {} {
    b.w
}
";
    fs::write(&iface_path, iface_src).map_err(|e| e.to_string())?;
    fs::write(&models_path, models_src).map_err(|e| e.to_string())?;
    fs::write(&main_path, main_src).map_err(|e| e.to_string())?;

    let root_uri = sn_lsp::workspace::path_to_file_uri(&pkg_dir);
    let iface_uri = sn_lsp::workspace::path_to_file_uri(&iface_path);
    let models_uri = sn_lsp::workspace::path_to_file_uri(&models_path);
    let main_uri = sn_lsp::workspace::path_to_file_uri(&main_path);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([("rootUri", Json::s(&root_uri))])),
    ])));
    for (uri, text) in [
        (&iface_uri, iface_src),
        (&models_uri, models_src),
        (&main_uri, main_src),
    ] {
        let _ = server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("version", Json::Number(1)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ])));
    }

    // 1. Prepare on interface `Measurable` -> kind 11, subtypes [Box (23), Shape (10)], supertypes [].
    let prep_iface = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(2)),
            ("method", Json::s("textDocument/prepareTypeHierarchy")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(&iface_uri))])),
                    (
                        "position",
                        Json::obj([("line", Json::Number(0)), ("character", Json::Number(16))]),
                    ),
                ]),
            ),
        ])))[0],
    )?;
    let iface_item = prep_iface
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .ok_or("missing Measurable TypeHierarchyItem")?;
    assert_eq!(
        iface_item.get("name").and_then(Json::as_str),
        Some("Measurable")
    );
    assert_eq!(iface_item.get("kind").and_then(Json::as_i64), Some(11));

    let subtypes_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(3)),
            ("method", Json::s("typeHierarchy/subtypes")),
            ("params", Json::obj([("item", iface_item.clone())])),
        ])))[0],
    )?;
    let subtypes = subtypes_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing subtypes array")?;
    assert_eq!(subtypes.len(), 2, "expected [Box, Shape], got {subtypes:?}");
    assert_eq!(subtypes[0].get("name").and_then(Json::as_str), Some("Box"));
    assert_eq!(subtypes[0].get("kind").and_then(Json::as_i64), Some(23));
    assert_eq!(
        subtypes[1].get("name").and_then(Json::as_str),
        Some("Shape")
    );
    assert_eq!(subtypes[1].get("kind").and_then(Json::as_i64), Some(10));

    let iface_supers = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(4)),
            ("method", Json::s("typeHierarchy/supertypes")),
            ("params", Json::obj([("item", iface_item.clone())])),
        ])))[0],
    )?;
    assert_eq!(
        iface_supers
            .get("result")
            .and_then(Json::as_array)
            .map(<[_]>::len),
        Some(0)
    );

    // 2. Prepare on struct `Box` -> kind 23, supertypes [Measurable (11)], subtypes [].
    let prep_box = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(5)),
            ("method", Json::s("textDocument/prepareTypeHierarchy")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(&models_uri))])),
                    (
                        "position",
                        Json::obj([("line", Json::Number(2)), ("character", Json::Number(12))]),
                    ),
                ]),
            ),
        ])))[0],
    )?;
    let box_item = prep_box
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .ok_or("missing Box TypeHierarchyItem")?;
    assert_eq!(box_item.get("name").and_then(Json::as_str), Some("Box"));
    assert_eq!(box_item.get("kind").and_then(Json::as_i64), Some(23));

    let box_supers = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(6)),
            ("method", Json::s("typeHierarchy/supertypes")),
            ("params", Json::obj([("item", box_item.clone())])),
        ])))[0],
    )?;
    let supers = box_supers
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing supertypes array")?;
    assert_eq!(supers.len(), 1);
    assert_eq!(
        supers[0].get("name").and_then(Json::as_str),
        Some("Measurable")
    );
    assert_eq!(supers[0].get("kind").and_then(Json::as_i64), Some(11));

    let box_subs = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(7)),
            ("method", Json::s("typeHierarchy/subtypes")),
            ("params", Json::obj([("item", box_item.clone())])),
        ])))[0],
    )?;
    assert_eq!(
        box_subs
            .get("result")
            .and_then(Json::as_array)
            .map(<[_]>::len),
        Some(0)
    );

    // 3. Forged out-of-workspace URI returns [].
    let forged = Json::obj([
        ("name", Json::s("Measurable")),
        ("kind", Json::Number(11)),
        ("uri", Json::s("file:///etc/passwd")),
        (
            "data",
            Json::obj([
                ("uri", Json::s("file:///etc/passwd")),
                ("name", Json::s("Measurable")),
                ("kind", Json::s("interface")),
            ]),
        ),
    ]);
    for (req_id, method) in [
        (8, "typeHierarchy/supertypes"),
        (9, "typeHierarchy/subtypes"),
    ] {
        let resp = json::parse_json(
            &server.handle_message(&json::to_json_string(&Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("id", Json::Number(req_id)),
                ("method", Json::s(method)),
                ("params", Json::obj([("item", forged.clone())])),
            ])))[0],
        )?;
        assert_eq!(
            resp.get("result").and_then(Json::as_array).map(<[_]>::len),
            Some(0),
            "forged URI must return [] for {method}"
        );
    }

    let _ = fs::remove_dir_all(&pkg_dir);
    Ok(())
}

#[test]
fn semantic_tokens_range_clips_to_requested_viewport() -> Result<(), String> {
    let src = "\
// line 0 comment
pub fn add(a: U32, b: U32) -> U32 ! {} {
    a + b
}
";
    let uri = "file:///workspace/tok_range.sn";
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([])),
    ])));
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("version", Json::Number(1)),
                    ("text", Json::s(src)),
                ]),
            )]),
        ),
    ])));

    let decode = |data: &[Json]| -> Vec<(i64, i64, i64, i64)> {
        let mut line = 0i64;
        let mut col = 0i64;
        let mut out = Vec::new();
        for c in data.as_chunks::<5>().0 {
            let dl = c[0].as_i64().unwrap_or(0);
            let dc = c[1].as_i64().unwrap_or(0);
            let len = c[2].as_i64().unwrap_or(0);
            let kind = c[3].as_i64().unwrap_or(0);
            line += dl;
            col = if dl == 0 { col + dc } else { dc };
            out.push((line, col, len, kind));
        }
        out
    };

    let full_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(2)),
            ("method", Json::s("textDocument/semanticTokens/full")),
            (
                "params",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
            ),
        ])))[0],
    )?;
    let full_toks = decode(
        full_resp
            .get("result")
            .and_then(|r| r.get("data"))
            .and_then(Json::as_array)
            .ok_or("missing full tokens")?,
    );

    // Middle line (line 2: `    a + b`) should emit only the `+` operator token.
    let line_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(3)),
            ("method", Json::s("textDocument/semanticTokens/range")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    (
                        "range",
                        Json::obj([
                            (
                                "start",
                                Json::obj([
                                    ("line", Json::Number(2)),
                                    ("character", Json::Number(0)),
                                ]),
                            ),
                            (
                                "end",
                                Json::obj([
                                    ("line", Json::Number(3)),
                                    ("character", Json::Number(0)),
                                ]),
                            ),
                        ]),
                    ),
                ]),
            ),
        ])))[0],
    )?;
    let line_toks = decode(
        line_resp
            .get("result")
            .and_then(|r| r.get("data"))
            .and_then(Json::as_array)
            .ok_or("missing range tokens")?,
    );
    let expected_line2: Vec<_> = full_toks.into_iter().filter(|t| t.0 == 2).collect();
    assert_eq!(line_toks, expected_line2);
    assert_eq!(line_toks.len(), 1);

    // Sub-line range on line 1 covering only `pub fn`.
    let sub_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(4)),
            ("method", Json::s("textDocument/semanticTokens/range")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    (
                        "range",
                        Json::obj([
                            (
                                "start",
                                Json::obj([
                                    ("line", Json::Number(1)),
                                    ("character", Json::Number(0)),
                                ]),
                            ),
                            (
                                "end",
                                Json::obj([
                                    ("line", Json::Number(1)),
                                    ("character", Json::Number(6)),
                                ]),
                            ),
                        ]),
                    ),
                ]),
            ),
        ])))[0],
    )?;
    let sub_toks = decode(
        sub_resp
            .get("result")
            .and_then(|r| r.get("data"))
            .and_then(Json::as_array)
            .ok_or("missing sub-line tokens")?,
    );
    assert_eq!(sub_toks, vec![(1, 0, 3, 0), (1, 4, 2, 0)]);

    // Inverted range returns empty data.
    let inv_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(5)),
            ("method", Json::s("textDocument/semanticTokens/range")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    (
                        "range",
                        Json::obj([
                            (
                                "start",
                                Json::obj([
                                    ("line", Json::Number(3)),
                                    ("character", Json::Number(0)),
                                ]),
                            ),
                            (
                                "end",
                                Json::obj([
                                    ("line", Json::Number(1)),
                                    ("character", Json::Number(0)),
                                ]),
                            ),
                        ]),
                    ),
                ]),
            ),
        ])))[0],
    )?;
    assert_eq!(
        inv_resp
            .get("result")
            .and_then(|r| r.get("data"))
            .and_then(Json::as_array)
            .map(<[_]>::len),
        Some(0)
    );
    Ok(())
}

#[test]
fn workspace_diagnostic_and_did_change_configuration_refresh_open_docs() -> Result<(), String> {
    let clean_uri = "file:///workspace/clean.sn";
    let clean_src = "pub fn ok(x: U64) -> U64 ! {} {\n    x + 1\n}\n";
    let alloc_uri = "file:///workspace/alloc.sn";
    let alloc_src = "\
extern fn heap_alloc(n: U64) -> U64 ! {Alloc}
pub fn use_alloc() -> U64 ! {Alloc} {
    heap_alloc(8)
}
";
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([])),
    ])));
    for (uri, text) in [(clean_uri, clean_src), (alloc_uri, alloc_src)] {
        let _ = server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("version", Json::Number(1)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ])));
    }

    // 1. Initial workspace/diagnostic -> both full with empty items.
    let wd1 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(2)),
            ("method", Json::s("workspace/diagnostic")),
            (
                "params",
                Json::obj([("previousResultIds", Json::Array(Vec::new()))]),
            ),
        ])))[0],
    )?;
    let items1 = wd1
        .get("result")
        .and_then(|r| r.get("items"))
        .and_then(Json::as_array)
        .ok_or("missing workspace/diagnostic items")?;
    assert_eq!(items1.len(), 2);
    let mut prev_ids = Vec::new();
    for item in items1 {
        assert_eq!(item.get("kind").and_then(Json::as_str), Some("full"));
        assert_eq!(
            item.get("items").and_then(Json::as_array).map(<[_]>::len),
            Some(0)
        );
        let uri = item
            .get("uri")
            .and_then(Json::as_str)
            .ok_or("missing uri")?;
        let rid = item
            .get("resultId")
            .and_then(Json::as_str)
            .ok_or("missing resultId")?;
        assert!(!rid.is_empty());
        prev_ids.push(Json::obj([("uri", Json::s(uri)), ("value", Json::s(rid))]));
    }

    // 2. Repeat workspace/diagnostic with previousResultIds -> both unchanged.
    let wd2 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(3)),
            ("method", Json::s("workspace/diagnostic")),
            (
                "params",
                Json::obj([("previousResultIds", Json::Array(prev_ids.clone()))]),
            ),
        ])))[0],
    )?;
    let items2 = wd2
        .get("result")
        .and_then(|r| r.get("items"))
        .and_then(Json::as_array)
        .ok_or("missing second workspace/diagnostic items")?;
    assert_eq!(items2.len(), 2);
    for item in items2 {
        assert_eq!(item.get("kind").and_then(Json::as_str), Some("unchanged"));
    }

    // 3. No-op didChangeConfiguration does not trigger re-analysis.
    let runs_before = server.analysis_runs();
    let noop = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didChangeConfiguration")),
        (
            "params",
            Json::obj([(
                "settings",
                Json::obj([("shulni", Json::obj([("profile", Json::s("host"))]))]),
            )]),
        ),
    ])));
    assert!(noop.is_empty());
    assert_eq!(server.analysis_runs(), runs_before);

    // 4. Switch to rp2350 -> refreshes both docs and flags alloc_uri.
    let mcu_notifs = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didChangeConfiguration")),
        (
            "params",
            Json::obj([(
                "settings",
                Json::obj([("shulni", Json::obj([("profile", Json::s("rp2350"))]))]),
            )]),
        ),
    ])));
    assert_eq!(server.profile(), TargetProfile::McuStaticVault.into());
    assert_eq!(mcu_notifs.len(), 2);

    // 5. Old previousResultIds are invalidated -> full reports with non-empty alloc diagnostics.
    let wd3 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(4)),
            ("method", Json::s("workspace/diagnostic")),
            (
                "params",
                Json::obj([("previousResultIds", Json::Array(prev_ids))]),
            ),
        ])))[0],
    )?;
    let items3 = wd3
        .get("result")
        .and_then(|r| r.get("items"))
        .and_then(Json::as_array)
        .ok_or("missing third workspace/diagnostic items")?;
    let alloc_report = items3
        .iter()
        .find(|i| i.get("uri").and_then(Json::as_str) == Some(alloc_uri))
        .ok_or("missing alloc report")?;
    assert_eq!(
        alloc_report.get("kind").and_then(Json::as_str),
        Some("full")
    );
    assert!(
        alloc_report
            .get("items")
            .and_then(Json::as_array)
            .is_some_and(|a| !a.is_empty()),
        "expected MCU diagnostic on alloc.sn, got {alloc_report:?}"
    );

    // 6. Switch back to host via top-level settings object -> diagnostics clear.
    let host_notifs = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didChangeConfiguration")),
        (
            "params",
            Json::obj([("settings", Json::obj([("profile", Json::s("host"))]))]),
        ),
    ])));
    assert_eq!(server.profile(), TargetProfile::HostOsSlab.into());
    assert_eq!(host_notifs.len(), 2);
    for raw in &host_notifs {
        let msg = json::parse_json(raw)?;
        assert_eq!(
            msg.get("params")
                .and_then(|p| p.get("diagnostics"))
                .and_then(Json::as_array)
                .map(<[_]>::len),
            Some(0),
            "expected cleared diagnostics on host profile, got {msg:?}"
        );
    }
    Ok(())
}

#[test]
fn context_aware_completion_covers_dot_path_effect_attr_and_locals() -> Result<(), String> {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pkg_dir = std::env::temp_dir().join(format!("sn-lsp-comp-{}-{nanos}", std::process::id()));
    let src_dir = pkg_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    fs::write(
        pkg_dir.join("sn.toml"),
        "[package]\nname = \"comp_demo\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n",
    )
    .map_err(|e| e.to_string())?;

    let iface_path = src_dir.join("iface.sn");
    let iface_src = "\
pub interface Measurable {
    fn size(self: &Box) -> U32 ! {}
}
";
    let models_path = src_dir.join("models.sn");
    let models_src = "\
use iface::Measurable

pub struct Box {
    w: U32,
}

pub enum Shape {
    Dot,
    Circle(U32),
}

impl Measurable for Box {
    pub fn size(self: &Box) -> U32 ! {} {
        self.w
    }
}

fn private_helper() -> U32 ! {} {
    0
}
";
    let main_path = src_dir.join("main.sn");
    let main_src = "\
use iface::Measurable
use models::Box
use models::Shape

@no
pub fn run(b: &Box, h: Handle<Box>) -> U32 ! { Io,  {
    let local_val: U32 = 1
    let _x = b.
    let _y = h.
    let _z = Shape::
    let _w = Handle::
    let _m = models::
    local_v
}
";
    fs::write(&iface_path, iface_src).map_err(|e| e.to_string())?;
    fs::write(&models_path, models_src).map_err(|e| e.to_string())?;
    fs::write(&main_path, main_src).map_err(|e| e.to_string())?;

    let root_uri = sn_lsp::workspace::path_to_file_uri(&pkg_dir);
    let main_uri = sn_lsp::workspace::path_to_file_uri(&main_path);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([("rootUri", Json::s(&root_uri))])),
    ])));

    let open_main = |srv: &mut LspServer, ver: i64, text: &str| {
        let _ = srv.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(&main_uri)),
                        ("version", Json::Number(ver)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ])));
    };
    let complete_at =
        |srv: &mut LspServer, id: i64, line: i64, ch: i64| -> Result<Vec<(String, i64)>, String> {
            let resp = json::parse_json(
                &srv.handle_message(&json::to_json_string(&Json::obj([
                    ("jsonrpc", Json::s("2.0")),
                    ("id", Json::Number(id)),
                    ("method", Json::s("textDocument/completion")),
                    (
                        "params",
                        Json::obj([
                            ("textDocument", Json::obj([("uri", Json::s(&main_uri))])),
                            (
                                "position",
                                Json::obj([
                                    ("line", Json::Number(line)),
                                    ("character", Json::Number(ch)),
                                ]),
                            ),
                        ]),
                    ),
                ])))[0],
            )?;
            let arr = resp
                .get("result")
                .and_then(Json::as_array)
                .ok_or("missing completion array")?;
            Ok(arr
                .iter()
                .filter_map(|c| {
                    Some((
                        c.get("label")?.as_str()?.to_owned(),
                        c.get("kind")?.as_i64()?,
                    ))
                })
                .collect())
        };

    // Valid parseable buffer for line-isolated mid-edit recovery tests.
    let valid_main = "\
use iface::Measurable
use models::Box
use models::Shape

pub fn run(b: &Box, h: Handle<Box>) -> U32 ! {} {
    let local_val: U32 = 1
    b.w + local_val
}
";
    // Line 4: `@no`
    let attr_src = valid_main.replacen("pub fn run", "@no\npub fn run", 1);
    open_main(&mut server, 1, &attr_src);
    let attrs = complete_at(&mut server, 2, 4, 3)?;
    assert_eq!(attrs, vec![("@no_trap".to_owned(), 14)]);

    // Line 4: effect row `! { Io, `
    let eff_src = valid_main.replace("! {} {", "! { Io,  {");
    open_main(&mut server, 2, &eff_src);
    let effs = complete_at(&mut server, 3, 4, 52)?;
    let eff_labels: Vec<&str> = effs.iter().map(|(l, _)| l.as_str()).collect();
    assert!(!eff_labels.contains(&"Io"), "must skip already-present Io");
    assert!(
        !eff_labels.contains(&"while"),
        "must not emit keywords inside effect row"
    );
    for expected in [
        "Timer", "Task", "Alloc", "BlockFfi", "PqcKem", "PqcSign", "Entropy",
    ] {
        assert!(
            eff_labels.contains(&expected),
            "missing effect {expected} in {eff_labels:?}"
        );
    }

    // Line 6: mid-edit dot completion on `b.` (recovers AST by replacing line 6).
    let box_dot_src = valid_main.replace("b.w + local_val", "b.");
    open_main(&mut server, 3, &box_dot_src);
    let b_items = complete_at(&mut server, 4, 6, 6)?;
    assert!(
        b_items.contains(&("w".to_owned(), 5)),
        "expected field w (5), got {b_items:?}"
    );
    assert!(
        b_items.contains(&("size".to_owned(), 2)),
        "expected method size (2), got {b_items:?}"
    );
    assert!(
        !b_items.iter().any(|(l, _)| l == "while"),
        "dot completion must exclude keywords"
    );

    // Line 6: dot completion on `h.` (`Handle<Box>`).
    let handle_dot_src = valid_main.replace("b.w + local_val", "h.");
    open_main(&mut server, 4, &handle_dot_src);
    let h_items = complete_at(&mut server, 5, 6, 6)?;
    for name in ["index", "generation", "is_valid"] {
        assert!(
            h_items.contains(&(name.to_owned(), 2)),
            "expected Handle method {name}, got {h_items:?}"
        );
    }

    // Line 6: path completion on `Shape::`.
    let enum_path_src = valid_main.replace("b.w + local_val", "Shape::");
    open_main(&mut server, 5, &enum_path_src);
    let s_items = complete_at(&mut server, 6, 6, 11)?;
    assert!(
        s_items.contains(&("Dot".to_owned(), 20)) && s_items.contains(&("Circle".to_owned(), 20)),
        "expected enum variants [Dot, Circle], got {s_items:?}"
    );

    // Line 6: path completion on `Handle::`.
    let handle_path_src = valid_main.replace("b.w + local_val", "Handle::");
    open_main(&mut server, 6, &handle_path_src);
    let hn_items = complete_at(&mut server, 7, 6, 12)?;
    assert_eq!(hn_items, vec![("new".to_owned(), 3)]);

    // Line 6: path completion on `models::`.
    let mod_path_src = valid_main.replace("b.w + local_val", "models::");
    open_main(&mut server, 7, &mod_path_src);
    let m_items = complete_at(&mut server, 8, 6, 12)?;
    let m_labels: Vec<&str> = m_items.iter().map(|(l, _)| l.as_str()).collect();
    assert!(
        m_labels.contains(&"Box") && m_labels.contains(&"Shape"),
        "expected pub items from models.sn, got {m_labels:?}"
    );
    assert!(
        !m_labels.contains(&"private_helper"),
        "must not expose private module items"
    );

    // Line 6: general identifier completion includes params/locals and excludes forbidden keywords.
    open_main(&mut server, 8, valid_main);
    let gen_items = complete_at(&mut server, 9, 6, 4)?;
    let gen_labels: Vec<&str> = gen_items.iter().map(|(l, _)| l.as_str()).collect();
    assert!(
        gen_labels.contains(&"local_val") && gen_labels.contains(&"b") && gen_labels.contains(&"h"),
        "expected locals/params in {gen_labels:?}"
    );
    for bad in guide::FORBIDDEN_KEYWORDS {
        assert!(
            !gen_labels.contains(&bad),
            "forbidden keyword {bad} must not appear in completion"
        );
    }

    let _ = fs::remove_dir_all(&pkg_dir);
    Ok(())
}

#[test]
fn declaration_jumps_from_impl_method_and_call_to_interface_method() -> Result<(), String> {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pkg_dir = std::env::temp_dir().join(format!("sn-lsp-decl-{}-{nanos}", std::process::id()));
    let src_dir = pkg_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    fs::write(
        pkg_dir.join("sn.toml"),
        "[package]\nname = \"decl_demo\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n",
    )
    .map_err(|e| e.to_string())?;

    let iface_path = src_dir.join("iface.sn");
    let iface_src = "\
pub interface Measurable {
    fn size(self: &Box) -> U32 ! {}
}
";
    let models_path = src_dir.join("models.sn");
    let models_src = "\
use iface::Measurable

pub struct Box {
    w: U32,
}

impl Measurable for Box {
    pub fn size(self: &Box) -> U32 ! {} {
        self.w
    }
}
";
    let main_path = src_dir.join("main.sn");
    let main_src = "\
use iface::Measurable
use models::Box

pub fn run(b: &Box) -> U32 ! {} {
    b.size()
}
";
    fs::write(&iface_path, iface_src).map_err(|e| e.to_string())?;
    fs::write(&models_path, models_src).map_err(|e| e.to_string())?;
    fs::write(&main_path, main_src).map_err(|e| e.to_string())?;

    let root_uri = sn_lsp::workspace::path_to_file_uri(&pkg_dir);
    let iface_uri = sn_lsp::workspace::path_to_file_uri(&iface_path);
    let models_uri = sn_lsp::workspace::path_to_file_uri(&models_path);
    let main_uri = sn_lsp::workspace::path_to_file_uri(&main_path);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([("rootUri", Json::s(&root_uri))])),
    ])));
    for (uri, text) in [
        (&iface_uri, iface_src),
        (&models_uri, models_src),
        (&main_uri, main_src),
    ] {
        let _ = server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("version", Json::Number(1)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ])));
    }

    let decl_at =
        |srv: &mut LspServer, id: i64, uri: &str, line: i64, ch: i64| -> Result<Json, String> {
            let resp = json::parse_json(
                &srv.handle_message(&json::to_json_string(&Json::obj([
                    ("jsonrpc", Json::s("2.0")),
                    ("id", Json::Number(id)),
                    ("method", Json::s("textDocument/declaration")),
                    (
                        "params",
                        Json::obj([
                            ("textDocument", Json::obj([("uri", Json::s(uri))])),
                            (
                                "position",
                                Json::obj([
                                    ("line", Json::Number(line)),
                                    ("character", Json::Number(ch)),
                                ]),
                            ),
                        ]),
                    ),
                ])))[0],
            )?;
            Ok(resp.get("result").cloned().unwrap_or(Json::Null))
        };

    // 1. From `impl` method `size` -> interface method `size` in iface.sn line 1.
    let from_impl = decl_at(&mut server, 2, &models_uri, 7, 12)?;
    assert_eq!(
        from_impl.get("uri").and_then(Json::as_str),
        Some(iface_uri.as_str())
    );
    assert_eq!(
        from_impl
            .get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Json::as_i64),
        Some(1)
    );

    // 2. From dot-method call `b.size()` -> interface method `size` in iface.sn line 1.
    let from_call = decl_at(&mut server, 3, &main_uri, 4, 7)?;
    assert_eq!(
        from_call.get("uri").and_then(Json::as_str),
        Some(iface_uri.as_str())
    );
    assert_eq!(
        from_call
            .get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Json::as_i64),
        Some(1)
    );

    // 3. Regular struct reference `Box` falls back to definition in models.sn.
    let fallback = decl_at(&mut server, 4, &main_uri, 3, 16)?;
    assert_eq!(
        fallback.get("uri").and_then(Json::as_str),
        Some(models_uri.as_str())
    );

    let _ = fs::remove_dir_all(&pkg_dir);
    Ok(())
}

#[test]
fn workspace_folders_initialize_and_did_change_workspace_folders() -> Result<(), String> {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let base = std::env::temp_dir().join(format!("sn-lsp-wf-{}-{nanos}", std::process::id()));
    let pkg_a = base.join("pkg_a");
    let pkg_b = base.join("pkg_b");
    fs::create_dir_all(pkg_a.join("src")).map_err(|e| e.to_string())?;
    fs::create_dir_all(pkg_b.join("src")).map_err(|e| e.to_string())?;
    fs::write(
        pkg_a.join("sn.toml"),
        "[package]\nname = \"alpha_pkg\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        pkg_a.join("src/lib.sn"),
        "pub fn alpha_only() -> U32 ! {} { 1 }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        pkg_b.join("sn.toml"),
        "[package]\nname = \"beta_pkg\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        pkg_b.join("src/lib.sn"),
        "pub fn beta_only() -> U32 ! {} { 2 }\n",
    )
    .map_err(|e| e.to_string())?;

    let pkg_a_uri = sn_lsp::workspace::path_to_file_uri(&pkg_a);
    let pkg_b_uri = sn_lsp::workspace::path_to_file_uri(&pkg_b);
    let scratch_uri = "file:///workspace/scratch.sn";
    let scratch_src = "pub fn ping() -> U32 ! {} { 0 }\n";

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([(
                "workspaceFolders",
                Json::Array(vec![Json::obj([
                    ("uri", Json::s(&pkg_a_uri)),
                    ("name", Json::s("pkg_a")),
                ])]),
            )]),
        ),
    ])));
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(scratch_uri)),
                    ("version", Json::Number(1)),
                    ("text", Json::s(scratch_src)),
                ]),
            )]),
        ),
    ])));

    let sym_names = |srv: &mut LspServer, id: i64, query: &str| -> Result<Vec<String>, String> {
        let resp = json::parse_json(
            &srv.handle_message(&json::to_json_string(&Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("id", Json::Number(id)),
                ("method", Json::s("workspace/symbol")),
                ("params", Json::obj([("query", Json::s(query))])),
            ])))[0],
        )?;
        Ok(resp
            .get("result")
            .and_then(Json::as_array)
            .ok_or("missing symbol array")?
            .iter()
            .filter_map(|s| s.get("name").and_then(Json::as_str).map(str::to_owned))
            .collect())
    };

    assert!(sym_names(&mut server, 2, "alpha_only")?.contains(&"alpha_only".to_owned()));
    assert!(!sym_names(&mut server, 3, "beta_only")?.contains(&"beta_only".to_owned()));

    let diag1 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(4)),
            ("method", Json::s("textDocument/diagnostic")),
            (
                "params",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(scratch_uri))]))]),
            ),
        ])))[0],
    )?;
    let rid1 = diag1
        .get("result")
        .and_then(|r| r.get("resultId"))
        .and_then(Json::as_str)
        .ok_or("missing resultId")?
        .to_owned();

    // No-op duplicate add does not trigger re-analysis.
    let runs_before = server.analysis_runs();
    let noop = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didChangeWorkspaceFolders")),
        (
            "params",
            Json::obj([(
                "event",
                Json::obj([
                    (
                        "added",
                        Json::Array(vec![Json::obj([
                            ("uri", Json::s(&pkg_a_uri)),
                            ("name", Json::s("pkg_a")),
                        ])]),
                    ),
                    ("removed", Json::Array(Vec::new())),
                ]),
            )]),
        ),
    ])));
    assert!(noop.is_empty());
    assert_eq!(server.analysis_runs(), runs_before);

    // BiDi / control-char folder URI is silently ignored.
    let bidi = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didChangeWorkspaceFolders")),
        (
            "params",
            Json::obj([(
                "event",
                Json::obj([
                    (
                        "added",
                        Json::Array(vec![Json::obj([
                            ("uri", Json::s("file:///tmp/\u{202E}evil")),
                            ("name", Json::s("evil")),
                        ])]),
                    ),
                    ("removed", Json::Array(Vec::new())),
                ]),
            )]),
        ),
    ])));
    assert!(bidi.is_empty());
    assert_eq!(server.workspace_folders().len(), 1);

    // Swap pkg_a -> pkg_b refreshes open docs, invalidates resultId, and switches symbol scope.
    let swap_notifs = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didChangeWorkspaceFolders")),
        (
            "params",
            Json::obj([(
                "event",
                Json::obj([
                    (
                        "added",
                        Json::Array(vec![Json::obj([
                            ("uri", Json::s(&pkg_b_uri)),
                            ("name", Json::s("pkg_b")),
                        ])]),
                    ),
                    (
                        "removed",
                        Json::Array(vec![Json::obj([
                            ("uri", Json::s(&pkg_a_uri)),
                            ("name", Json::s("pkg_a")),
                        ])]),
                    ),
                ]),
            )]),
        ),
    ])));
    assert_eq!(swap_notifs.len(), 1);
    assert!(sym_names(&mut server, 5, "beta_only")?.contains(&"beta_only".to_owned()));
    assert!(!sym_names(&mut server, 6, "alpha_only")?.contains(&"alpha_only".to_owned()));

    let diag2 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(7)),
            ("method", Json::s("textDocument/diagnostic")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(scratch_uri))])),
                    ("previousResultId", Json::s(&rid1)),
                ]),
            ),
        ])))[0],
    )?;
    assert_eq!(
        diag2
            .get("result")
            .and_then(|r| r.get("kind"))
            .and_then(Json::as_str),
        Some("full")
    );

    let _ = fs::remove_dir_all(&base);
    Ok(())
}

#[test]
fn semantic_tokens_full_delta_computes_minimal_edits_and_falls_back_on_miss() -> Result<(), String>
{
    let apply_edits = |base: &[i64], edits: &[Json]| -> Vec<i64> {
        let mut out = base.to_vec();
        for edit in edits {
            let start = edit.get("start").and_then(Json::as_i64).unwrap_or(0) as usize;
            let del = edit.get("deleteCount").and_then(Json::as_i64).unwrap_or(0) as usize;
            let data: Vec<i64> = edit
                .get("data")
                .and_then(Json::as_array)
                .map(|arr| arr.iter().filter_map(Json::as_i64).collect())
                .unwrap_or_default();
            let end = start.saturating_add(del).min(out.len());
            out.splice(start..end, data);
        }
        out
    };

    let src = "\
// header
pub fn add(a: U32, b: U32) -> U32 ! {} {
    a + b
}
";
    let uri = "file:///workspace/st_delta.sn";
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([])),
    ])));
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("version", Json::Number(1)),
                    ("text", Json::s(src)),
                ]),
            )]),
        ),
    ])));

    // 1. Initial full request returns resultId + data.
    let full1 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(2)),
            ("method", Json::s("textDocument/semanticTokens/full")),
            (
                "params",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
            ),
        ])))[0],
    )?;
    let rid1 = full1
        .get("result")
        .and_then(|r| r.get("resultId"))
        .and_then(Json::as_str)
        .ok_or("missing full1 resultId")?
        .to_owned();
    let data1: Vec<i64> = full1
        .get("result")
        .and_then(|r| r.get("data"))
        .and_then(Json::as_array)
        .ok_or("missing full1 data")?
        .iter()
        .filter_map(Json::as_i64)
        .collect();
    assert!(!data1.is_empty());

    // 2. Same previousResultId returns empty edits.
    let same = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(3)),
            ("method", Json::s("textDocument/semanticTokens/full/delta")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("previousResultId", Json::s(&rid1)),
                ]),
            ),
        ])))[0],
    )?;
    assert_eq!(
        same.get("result")
            .and_then(|r| r.get("resultId"))
            .and_then(Json::as_str),
        Some(rid1.as_str())
    );
    assert_eq!(
        same.get("result")
            .and_then(|r| r.get("edits"))
            .and_then(Json::as_array)
            .map(<[_]>::len),
        Some(0)
    );

    // 3. Edit line 2 (`+` -> `+ 1 +`) and verify delta reconstructs fresh full data exactly.
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didChange")),
        (
            "params",
            Json::obj([
                (
                    "textDocument",
                    Json::obj([("uri", Json::s(uri)), ("version", Json::Number(2))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![Json::obj([
                        (
                            "range",
                            Json::obj([
                                (
                                    "start",
                                    Json::obj([
                                        ("line", Json::Number(2)),
                                        ("character", Json::Number(4)),
                                    ]),
                                ),
                                (
                                    "end",
                                    Json::obj([
                                        ("line", Json::Number(2)),
                                        ("character", Json::Number(9)),
                                    ]),
                                ),
                            ]),
                        ),
                        ("text", Json::s("a + 1 + b")),
                    ])]),
                ),
            ]),
        ),
    ])));
    let delta = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(4)),
            ("method", Json::s("textDocument/semanticTokens/full/delta")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("previousResultId", Json::s(&rid1)),
                ]),
            ),
        ])))[0],
    )?;
    let edits = delta
        .get("result")
        .and_then(|r| r.get("edits"))
        .and_then(Json::as_array)
        .ok_or("missing delta edits")?;
    assert_eq!(edits.len(), 1);
    let reconstructed = apply_edits(&data1, edits);

    let full2 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(5)),
            ("method", Json::s("textDocument/semanticTokens/full")),
            (
                "params",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
            ),
        ])))[0],
    )?;
    let data2: Vec<i64> = full2
        .get("result")
        .and_then(|r| r.get("data"))
        .and_then(Json::as_array)
        .ok_or("missing full2 data")?
        .iter()
        .filter_map(Json::as_i64)
        .collect();
    assert_eq!(reconstructed, data2);

    // 4. Stale previousResultId falls back to full data payload.
    let miss = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(6)),
            ("method", Json::s("textDocument/semanticTokens/full/delta")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("previousResultId", Json::s("stale-id")),
                ]),
            ),
        ])))[0],
    )?;
    assert!(miss.get("result").and_then(|r| r.get("data")).is_some());
    assert!(miss.get("result").and_then(|r| r.get("edits")).is_none());

    // 5. Closing clears cache so reopening + old resultId falls back to full data.
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didClose")),
        (
            "params",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
        ),
    ])));
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("version", Json::Number(3)),
                    ("text", Json::s(src)),
                ]),
            )]),
        ),
    ])));
    let after_close = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(7)),
            ("method", Json::s("textDocument/semanticTokens/full/delta")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("previousResultId", Json::s(&rid1)),
                ]),
            ),
        ])))[0],
    )?;
    assert!(
        after_close
            .get("result")
            .and_then(|r| r.get("data"))
            .is_some()
    );
    Ok(())
}

#[test]
fn completion_item_resolve_enriches_docs_and_scrubs_secrets() -> Result<(), String> {
    let uri = "file:///workspace/resolve_demo.sn";
    let src = "\
pub struct Widget {
    w: U32,
}

@no_trap
pub fn compute(a: U32) -> U32 ! {Io} {
    a
}
";
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([])),
    ])));
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("version", Json::Number(1)),
                    ("text", Json::s(src)),
                ]),
            )]),
        ),
    ])));

    let comp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(2)),
            ("method", Json::s("textDocument/completion")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    (
                        "position",
                        Json::obj([("line", Json::Number(6)), ("character", Json::Number(4))]),
                    ),
                ]),
            ),
        ])))[0],
    )?;
    let items = comp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing completion items")?;

    let resolve_item = |srv: &mut LspServer, id: i64, item: &Json| -> Result<String, String> {
        let resp = json::parse_json(
            &srv.handle_message(&json::to_json_string(&Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("id", Json::Number(id)),
                ("method", Json::s("completionItem/resolve")),
                ("params", item.clone()),
            ])))[0],
        )?;
        let doc = resp
            .get("result")
            .and_then(|r| r.get("documentation"))
            .ok_or("missing documentation")?;
        assert_eq!(doc.get("kind").and_then(Json::as_str), Some("markdown"));
        Ok(doc
            .get("value")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_owned())
    };

    for (idx, (label, needle)) in [
        ("compute", "fn compute(a: U32) -> U32 ! {Io}"),
        ("Widget", "struct Widget"),
        ("@no_trap", "@no_trap"),
        ("Io", "Effect `Io`"),
    ]
    .into_iter()
    .enumerate()
    {
        let item = items
            .iter()
            .find(|c| c.get("label").and_then(Json::as_str) == Some(label))
            .ok_or_else(|| format!("missing completion item {label}"))?;
        let md = resolve_item(&mut server, 10 + idx as i64, item)?;
        assert!(md.contains(needle), "expected {needle:?} in {md:?}");
    }

    // Forged out-of-workspace data.uri must not leak or panic.
    let forged = Json::obj([
        ("label", Json::s("UnknownThing")),
        ("data", Json::obj([("uri", Json::s("file:///etc/passwd"))])),
    ]);
    let forged_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(20)),
            ("method", Json::s("completionItem/resolve")),
            ("params", forged),
        ])))[0],
    )?;
    assert!(
        forged_resp
            .get("result")
            .and_then(|r| r.get("documentation"))
            .is_none()
    );
    Ok(())
}

#[test]
fn multi_root_workspace_folders_discovers_all_roots() -> Result<(), String> {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let base = std::env::temp_dir().join(format!("sn-lsp-mrwf-{}-{nanos}", std::process::id()));
    let pkg_a = base.join("pkg_a");
    let pkg_b = base.join("pkg_b");
    let pkg_c = base.join("pkg_c");
    for (dir, pkg_name, fn_name) in [
        (&pkg_a, "mr_alpha", "alpha_only"),
        (&pkg_b, "mr_beta", "beta_only"),
        (&pkg_c, "mr_gamma", "gamma_only"),
    ] {
        fs::create_dir_all(dir.join("src")).map_err(|e| e.to_string())?;
        fs::write(
            dir.join("sn.toml"),
            format!(
                "[package]\nname = \"{pkg_name}\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n"
            ),
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            dir.join("src/lib.sn"),
            format!("pub fn {fn_name}() -> U32 ! {{}} {{ 1 }}\n"),
        )
        .map_err(|e| e.to_string())?;
    }

    let uri_a = sn_lsp::workspace::path_to_file_uri(&pkg_a);
    let uri_b = sn_lsp::workspace::path_to_file_uri(&pkg_b);
    let uri_c = sn_lsp::workspace::path_to_file_uri(&pkg_c);
    let scratch_uri = "file:///workspace/mr_scratch.sn";

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([(
                "workspaceFolders",
                Json::Array(vec![
                    Json::obj([("uri", Json::s(&uri_a)), ("name", Json::s("pkg_a"))]),
                    Json::obj([("uri", Json::s(&uri_b)), ("name", Json::s("pkg_b"))]),
                ]),
            )]),
        ),
    ])));
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(scratch_uri)),
                    ("version", Json::Number(1)),
                    ("text", Json::s("pub fn ping() -> U32 ! {} { 0 }\n")),
                ]),
            )]),
        ),
    ])));

    let sym_names = |srv: &mut LspServer, id: i64, query: &str| -> Result<Vec<String>, String> {
        let resp = json::parse_json(
            &srv.handle_message(&json::to_json_string(&Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("id", Json::Number(id)),
                ("method", Json::s("workspace/symbol")),
                ("params", Json::obj([("query", Json::s(query))])),
            ])))[0],
        )?;
        Ok(resp
            .get("result")
            .and_then(Json::as_array)
            .ok_or("missing symbol array")?
            .iter()
            .filter_map(|s| s.get("name").and_then(Json::as_str).map(str::to_owned))
            .collect())
    };

    assert!(sym_names(&mut server, 2, "alpha_only")?.contains(&"alpha_only".to_owned()));
    assert!(sym_names(&mut server, 3, "beta_only")?.contains(&"beta_only".to_owned()));
    assert!(!sym_names(&mut server, 4, "gamma_only")?.contains(&"gamma_only".to_owned()));

    let diag1 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(5)),
            ("method", Json::s("textDocument/diagnostic")),
            (
                "params",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(scratch_uri))]))]),
            ),
        ])))[0],
    )?;
    let rid1 = diag1
        .get("result")
        .and_then(|r| r.get("resultId"))
        .and_then(Json::as_str)
        .ok_or("missing resultId")?
        .to_owned();

    // Adding a 3rd folder updates symbol discovery and invalidates pull-diagnostic resultId.
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didChangeWorkspaceFolders")),
        (
            "params",
            Json::obj([(
                "event",
                Json::obj([
                    (
                        "added",
                        Json::Array(vec![Json::obj([
                            ("uri", Json::s(&uri_c)),
                            ("name", Json::s("pkg_c")),
                        ])]),
                    ),
                    ("removed", Json::Array(Vec::new())),
                ]),
            )]),
        ),
    ])));
    assert!(sym_names(&mut server, 6, "alpha_only")?.contains(&"alpha_only".to_owned()));
    assert!(sym_names(&mut server, 7, "beta_only")?.contains(&"beta_only".to_owned()));
    assert!(sym_names(&mut server, 8, "gamma_only")?.contains(&"gamma_only".to_owned()));

    let diag2 = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(9)),
            ("method", Json::s("textDocument/diagnostic")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(scratch_uri))])),
                    ("previousResultId", Json::s(&rid1)),
                ]),
            ),
        ])))[0],
    )?;
    assert_eq!(
        diag2
            .get("result")
            .and_then(|r| r.get("kind"))
            .and_then(Json::as_str),
        Some("full")
    );

    let _ = fs::remove_dir_all(&base);
    Ok(())
}

#[test]
fn code_action_organize_imports_respects_only_filter_and_skips_comments() -> Result<(), String> {
    let uri = "file:///workspace/org_imp.sn";
    // Unsorted + duplicate `use` statements AND missing effect row (SN_IR_01).
    let messy_src = "\
use z::B
use a::A
use a::A

extern fn read_byte() -> U8 ! {Io}
pub fn missing_eff() -> U8 {
    read_byte()
}
";
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([])),
    ])));
    let open = |srv: &mut LspServer, ver: i64, text: &str| {
        let _ = srv.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("version", Json::Number(ver)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ])));
    };
    let actions_with_only =
        |srv: &mut LspServer, id: i64, only: &[&str]| -> Result<Vec<Json>, String> {
            let resp = json::parse_json(
                &srv.handle_message(&json::to_json_string(&Json::obj([
                    ("jsonrpc", Json::s("2.0")),
                    ("id", Json::Number(id)),
                    ("method", Json::s("textDocument/codeAction")),
                    (
                        "params",
                        Json::obj([
                            ("textDocument", Json::obj([("uri", Json::s(uri))])),
                            (
                                "range",
                                Json::obj([
                                    (
                                        "start",
                                        Json::obj([
                                            ("line", Json::Number(0)),
                                            ("character", Json::Number(0)),
                                        ]),
                                    ),
                                    (
                                        "end",
                                        Json::obj([
                                            ("line", Json::Number(10)),
                                            ("character", Json::Number(0)),
                                        ]),
                                    ),
                                ]),
                            ),
                            (
                                "context",
                                Json::obj([
                                    ("diagnostics", Json::Array(Vec::new())),
                                    (
                                        "only",
                                        Json::Array(only.iter().map(|s| Json::s(*s)).collect()),
                                    ),
                                ]),
                            ),
                        ]),
                    ),
                ])))[0],
            )?;
            Ok(resp
                .get("result")
                .and_then(Json::as_array)
                .ok_or("missing codeAction array")?
                .to_vec())
        };

    open(&mut server, 1, messy_src);
    let only_org = actions_with_only(&mut server, 2, &["source.organizeImports"])?;
    assert_eq!(only_org.len(), 1);
    assert_eq!(
        only_org[0].get("kind").and_then(Json::as_str),
        Some("source.organizeImports")
    );
    let new_text = only_org[0]
        .get("edit")
        .and_then(|e| e.get("changes"))
        .and_then(|c| c.get(uri))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|e| e.get("newText"))
        .and_then(Json::as_str);
    assert_eq!(new_text, Some("use a::A\nuse z::B"));

    // Hierarchical prefix `source` matches `source.organizeImports`.
    let by_source = actions_with_only(&mut server, 3, &["source"])?;
    assert_eq!(by_source.len(), 1);

    // `quickfix` excludes `source.organizeImports`.
    let qf_only = actions_with_only(&mut server, 4, &["quickfix"])?;
    assert!(!qf_only.is_empty());
    assert!(
        qf_only
            .iter()
            .all(|a| a.get("kind").and_then(Json::as_str) == Some("quickfix"))
    );

    // Already canonical `use` block emits no `source.organizeImports`.
    open(
        &mut server,
        2,
        "use a::A\nuse z::B\n\npub fn ok() -> U32 ! {} { 1 }\n",
    );
    assert!(actions_with_only(&mut server, 5, &["source.organizeImports"])?.is_empty());

    // Comment interleaved inside `use` block is skipped safely.
    open(
        &mut server,
        3,
        "use z::B\n// keep comment\nuse a::A\n\npub fn ok() -> U32 ! {} { 1 }\n",
    );
    assert!(actions_with_only(&mut server, 6, &["source.organizeImports"])?.is_empty());
    Ok(())
}

#[test]
fn on_type_formatting_indents_newline_and_formats_on_closing_brace() -> Result<(), String> {
    let uri = "file:///workspace/ontype.sn";
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([])),
    ])));
    let open = |srv: &mut LspServer, ver: i64, text: &str| {
        let _ = srv.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("version", Json::Number(ver)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ])));
    };
    let on_type =
        |srv: &mut LspServer, id: i64, line: i64, ch: &str| -> Result<Vec<Json>, String> {
            let resp = json::parse_json(
                &srv.handle_message(&json::to_json_string(&Json::obj([
                    ("jsonrpc", Json::s("2.0")),
                    ("id", Json::Number(id)),
                    ("method", Json::s("textDocument/onTypeFormatting")),
                    (
                        "params",
                        Json::obj([
                            ("textDocument", Json::obj([("uri", Json::s(uri))])),
                            (
                                "position",
                                Json::obj([
                                    ("line", Json::Number(line)),
                                    ("character", Json::Number(0)),
                                ]),
                            ),
                            ("ch", Json::s(ch)),
                            (
                                "options",
                                Json::obj([
                                    ("tabSize", Json::Number(4)),
                                    ("insertSpaces", Json::Bool(true)),
                                ]),
                            ),
                        ]),
                    ),
                ])))[0],
            )?;
            Ok(resp
                .get("result")
                .and_then(Json::as_array)
                .ok_or("missing onTypeFormatting array")?
                .to_vec())
        };

    // Comment `{` and string `"{"` before `pub fn` must not skew indent depth.
    let src_nl = "\
// ignore { brace
const _S: Str = \"{\";
pub fn demo() -> U32 ! {} {
1
    }
";
    open(&mut server, 1, src_nl);
    let body_edits = on_type(&mut server, 2, 3, "\n")?;
    assert_eq!(body_edits.len(), 1);
    assert_eq!(
        body_edits[0].get("newText").and_then(Json::as_str),
        Some("    ")
    );
    let close_edits = on_type(&mut server, 3, 4, "\n")?;
    assert_eq!(close_edits.len(), 1);
    assert_eq!(
        close_edits[0].get("newText").and_then(Json::as_str),
        Some("")
    );

    // `}` formats unformatted valid module.
    open(&mut server, 2, "pub fn demo() -> U32 ! {}{1}\n");
    let brace_edits = on_type(&mut server, 4, 0, "}")?;
    assert_eq!(brace_edits.len(), 1);
    assert!(
        brace_edits[0]
            .get("newText")
            .and_then(Json::as_str)
            .is_some_and(|t| t.contains("    1\n"))
    );

    // Already-formatted valid module returns [].
    let formatted = brace_edits[0]
        .get("newText")
        .and_then(Json::as_str)
        .ok_or("missing formatted text")?;
    open(&mut server, 3, formatted);
    assert!(on_type(&mut server, 5, 0, "}")?.is_empty());

    // Syntax-broken buffer returns [] safely.
    open(&mut server, 4, "pub fn broken( -> {");
    assert!(on_type(&mut server, 6, 0, "}")?.is_empty());
    Ok(())
}

#[test]
fn execute_command_runs_organize_imports_format_and_rejects_unknown() -> Result<(), String> {
    let uri = "file:///workspace/cmd_demo.sn";
    let src = "use z::B\nuse a::A\n\npub fn demo() -> U32 ! {}{1}\n";
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([])),
    ])));
    let _ = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("version", Json::Number(1)),
                    ("text", Json::s(src)),
                ]),
            )]),
        ),
    ])));

    let exec = |srv: &mut LspServer, id: i64, cmd: &str, args: Vec<Json>| -> Result<Json, String> {
        json::parse_json(
            &srv.handle_message(&json::to_json_string(&Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("id", Json::Number(id)),
                ("method", Json::s("workspace/executeCommand")),
                (
                    "params",
                    Json::obj([("command", Json::s(cmd)), ("arguments", Json::Array(args))]),
                ),
            ])))[0],
        )
    };

    // String URI argument form.
    let org1 = exec(&mut server, 2, "sn-lsp.organizeImports", vec![Json::s(uri)])?;
    let org1_text = org1
        .get("result")
        .and_then(|r| r.get("changes"))
        .and_then(|c| c.get(uri))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|e| e.get("newText"))
        .and_then(Json::as_str);
    assert_eq!(org1_text, Some("use a::A\nuse z::B"));

    // Object `{ uri }` argument form.
    let fmt = exec(
        &mut server,
        3,
        "sn-lsp.formatDocument",
        vec![Json::obj([("uri", Json::s(uri))])],
    )?;
    assert!(
        fmt.get("result")
            .and_then(|r| r.get("changes"))
            .and_then(|c| c.get(uri))
            .is_some()
    );

    // BiDi URI returns null safely.
    let bidi = exec(
        &mut server,
        4,
        "sn-lsp.organizeImports",
        vec![Json::s("file:///tmp/\u{202E}evil.sn")],
    )?;
    assert_eq!(bidi.get("result"), Some(&Json::Null));

    // Unknown command returns JSON-RPC -32602 error.
    let unknown = exec(&mut server, 5, "sn-lsp.nope", vec![])?;
    assert_eq!(
        unknown
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(Json::as_i64),
        Some(-32602)
    );
    Ok(())
}

fn temp_test_dir(label: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("sn-lsp-{label}-{}-{nanos}", std::process::id()))
}

#[test]
fn inlay_hint_code_lens_and_document_link_resolve_end_to_end() -> Result<(), String> {
    let dir = temp_test_dir("resolve-providers");
    let pkg_dir = dir.join("pkg");
    let _ = fs::create_dir_all(pkg_dir.join("src"));
    let pkg_dir = fs::canonicalize(&pkg_dir).unwrap_or(pkg_dir);
    let src_dir = pkg_dir.join("src");
    let _ = fs::write(
        pkg_dir.join("sn.toml"),
        "[package]\nname = \"resolve-demo\"\nversion = \"0.1.0\"\n",
    );
    let math_path = src_dir.join("math.sn");
    let main_path = src_dir.join("main.sn");
    let caller_path = src_dir.join("caller.sn");
    let math_src = "\
pub struct Vec2 {
    x: U32,
}
pub fn add_one(x: U32) -> U32 ! {} {
    x + 1
}
fn helper(x: U32) -> U32 ! {} {
    x
}
";
    let main_src = "\
use math::add_one

@crypto_leaf
pub fn seal_key(k: U32) -> U32 ! {} requires k > 0 {
    add_one(k)
}
";
    let caller_src = "\
use math::add_one
pub fn invoke(v: U32) -> U32 ! {} {
    add_one(v)
}
";
    let _ = fs::write(&math_path, math_src);
    let _ = fs::write(&main_path, main_src);
    let math_uri = sn_lsp::workspace::path_to_file_uri(&math_path);
    let main_uri = sn_lsp::workspace::path_to_file_uri(&main_path);
    let caller_uri = sn_lsp::workspace::path_to_file_uri(&caller_path);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([
                (
                    "rootUri",
                    Json::s(sn_lsp::workspace::path_to_file_uri(&pkg_dir)),
                ),
                ("capabilities", Json::obj([])),
            ]),
        ),
    ])));
    for (uri, text) in [(&math_uri, math_src), (&main_uri, main_src)] {
        server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("version", Json::Number(1)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ])));
    }

    // 1. inlayHint/resolve attaches markdown tooltip with signature and @crypto_leaf note.
    let hints_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(2)),
            ("method", Json::s("textDocument/inlayHint")),
            (
                "params",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(&main_uri))]))]),
            ),
        ])))[0],
    )?;
    let hint = hints_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .ok_or("missing inlayHint")?;
    assert_eq!(
        hint.get("data")
            .and_then(|d| d.get("name"))
            .and_then(Json::as_str),
        Some("seal_key")
    );
    let hint_resolved = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(3)),
            ("method", Json::s("inlayHint/resolve")),
            ("params", hint.clone()),
        ])))[0],
    )?;
    let tooltip_md = hint_resolved
        .get("result")
        .and_then(|r| r.get("tooltip"))
        .and_then(|t| t.get("value"))
        .and_then(Json::as_str)
        .ok_or("missing resolved inlayHint tooltip")?;
    assert!(tooltip_md.contains("fn seal_key"), "got: {tooltip_md}");
    assert!(
        tooltip_md.contains("Backend Tier 1 ISO C11"),
        "expected @crypto_leaf note, got: {tooltip_md}"
    );

    // 2. documentLink/resolve restores target URI and reports exported pub item count.
    let links_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(4)),
            ("method", Json::s("textDocument/documentLink")),
            (
                "params",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(&main_uri))]))]),
            ),
        ])))[0],
    )?;
    let link = links_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .ok_or("missing documentLink")?;
    assert_eq!(
        link.get("data")
            .and_then(|d| d.get("module"))
            .and_then(Json::as_str),
        Some("math::add_one")
    );
    let stripped_link = match link.clone() {
        Json::Object(mut m) => {
            m.remove("target");
            m.remove("tooltip");
            Json::Object(m)
        }
        other => other,
    };
    let link_resolved = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(5)),
            ("method", Json::s("documentLink/resolve")),
            ("params", stripped_link),
        ])))[0],
    )?;
    assert_eq!(
        link_resolved
            .get("result")
            .and_then(|r| r.get("target"))
            .and_then(Json::as_str),
        Some(math_uri.as_str())
    );
    let link_tip = link_resolved
        .get("result")
        .and_then(|r| r.get("tooltip"))
        .and_then(Json::as_str)
        .ok_or("missing resolved documentLink tooltip")?;
    assert!(
        link_tip.contains("math.sn (2 pub items)"),
        "expected 2 pub items tooltip, got: {link_tip}"
    );

    // 3. codeLens/resolve recomputes fresh caller count after stripping command and opening caller.
    let lens_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(6)),
            ("method", Json::s("textDocument/codeLens")),
            (
                "params",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(&math_uri))]))]),
            ),
        ])))[0],
    )?;
    let add_one_lens = lens_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| {
            a.iter().find(|item| {
                item.get("data")
                    .and_then(|d| d.get("name"))
                    .and_then(Json::as_str)
                    == Some("add_one")
            })
        })
        .ok_or("missing add_one codeLens")?;
    assert_eq!(
        add_one_lens
            .get("command")
            .and_then(|c| c.get("title"))
            .and_then(Json::as_str),
        Some("1 caller")
    );
    server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(&caller_uri)),
                    ("version", Json::Number(1)),
                    ("text", Json::s(caller_src)),
                ]),
            )]),
        ),
    ])));
    let stripped_lens = match add_one_lens.clone() {
        Json::Object(mut m) => {
            m.remove("command");
            Json::Object(m)
        }
        other => other,
    };
    let lens_resolved = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(7)),
            ("method", Json::s("codeLens/resolve")),
            ("params", stripped_lens),
        ])))[0],
    )?;
    assert_eq!(
        lens_resolved
            .get("result")
            .and_then(|r| r.get("command"))
            .and_then(|c| c.get("title"))
            .and_then(Json::as_str),
        Some("2 callers")
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn workspace_file_operations_sync_open_docs_and_diagnostics() -> Result<(), String> {
    let dir = temp_test_dir("file-ops");
    let pkg_dir = dir.join("pkg");
    let _ = fs::create_dir_all(pkg_dir.join("src"));
    let pkg_dir = fs::canonicalize(&pkg_dir).unwrap_or(pkg_dir);
    let src_dir = pkg_dir.join("src");
    let _ = fs::write(
        pkg_dir.join("sn.toml"),
        "[package]\nname = \"fileops_demo\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n",
    );
    let lib_path = src_dir.join("helper.sn");
    let moved_path = src_dir.join("helper_v2.sn");
    let main_path = src_dir.join("main.sn");
    let lib_src = "pub fn double(x: U32) -> U32 ! {} { x + x }\n";
    let main_src = "use helper::double\npub fn run(x: U32) -> U32 ! {} { double(x) }\n";
    let _ = fs::write(&main_path, main_src);

    let lib_uri = sn_lsp::workspace::path_to_file_uri(&lib_path);
    let moved_uri = sn_lsp::workspace::path_to_file_uri(&moved_path);
    let main_uri = sn_lsp::workspace::path_to_file_uri(&main_path);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([
                (
                    "rootUri",
                    Json::s(sn_lsp::workspace::path_to_file_uri(&pkg_dir)),
                ),
                ("capabilities", Json::obj([])),
            ]),
        ),
    ])));
    let open_out = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(&main_uri)),
                    ("version", Json::Number(1)),
                    ("text", Json::s(main_src)),
                ]),
            )]),
        ),
    ])));
    let init_diags = json::parse_json(&open_out[0])?;
    let init_diag_count = init_diags
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .map(<[_]>::len)
        .unwrap_or(0);
    assert!(
        init_diag_count > 0,
        "expected missing import diagnostic, got: {init_diags:?}"
    );

    // 1. didCreateFiles triggers sibling refresh and clears the missing-import error.
    let _ = fs::write(&lib_path, lib_src);
    let created_out = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didCreateFiles")),
        (
            "params",
            Json::obj([(
                "files",
                Json::Array(vec![Json::obj([("uri", Json::s(&lib_uri))])]),
            )]),
        ),
    ])));
    assert!(!created_out.is_empty());
    let after_create = json::parse_json(&created_out[0])?;
    assert_eq!(
        after_create
            .get("params")
            .and_then(|p| p.get("uri"))
            .and_then(Json::as_str),
        Some(main_uri.as_str())
    );
    assert_eq!(
        after_create
            .get("params")
            .and_then(|p| p.get("diagnostics"))
            .and_then(Json::as_array)
            .map(<[_]>::len),
        Some(0)
    );

    // 2. Open helper.sn, then didRenameFiles moves buffer to helper_v2.sn.
    server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(&lib_uri)),
                    ("version", Json::Number(3)),
                    ("text", Json::s(lib_src)),
                ]),
            )]),
        ),
    ])));
    let _ = fs::remove_file(&lib_path);
    let _ = fs::write(&moved_path, lib_src);
    let renamed_out = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didRenameFiles")),
        (
            "params",
            Json::obj([(
                "files",
                Json::Array(vec![Json::obj([
                    ("oldUri", Json::s(&lib_uri)),
                    ("newUri", Json::s(&moved_uri)),
                ])]),
            )]),
        ),
    ])));
    let mut saw_cleared_old = false;
    let mut saw_new_uri = false;
    let mut saw_main_refreshed = false;
    for msg in &renamed_out {
        let parsed = json::parse_json(msg)?;
        let uri = parsed
            .get("params")
            .and_then(|p| p.get("uri"))
            .and_then(Json::as_str);
        let diags = parsed
            .get("params")
            .and_then(|p| p.get("diagnostics"))
            .and_then(Json::as_array);
        if uri == Some(lib_uri.as_str()) && diags.map(<[_]>::len) == Some(0) {
            saw_cleared_old = true;
        }
        if uri == Some(moved_uri.as_str()) {
            saw_new_uri = true;
        }
        if uri == Some(main_uri.as_str()) {
            saw_main_refreshed = true;
        }
    }
    assert!(saw_cleared_old, "expected oldUri diagnostics cleared");
    assert!(saw_new_uri, "expected newUri diagnostics published");
    assert!(saw_main_refreshed, "expected sibling main.sn refreshed");

    // 3. didDeleteFiles removes moved doc and clears its diagnostics.
    let deleted_out = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("workspace/didDeleteFiles")),
        (
            "params",
            Json::obj([(
                "files",
                Json::Array(vec![Json::obj([("uri", Json::s(&moved_uri))])]),
            )]),
        ),
    ])));
    assert!(
        deleted_out.iter().any(|m| {
            json::parse_json(m).ok().is_some_and(|p| {
                p.get("params")
                    .and_then(|q| q.get("uri"))
                    .and_then(Json::as_str)
                    == Some(moved_uri.as_str())
                    && p.get("params")
                        .and_then(|q| q.get("diagnostics"))
                        .and_then(Json::as_array)
                        .map(<[_]>::len)
                        == Some(0)
            })
        }),
        "expected deleted URI diagnostics cleared"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn code_action_and_workspace_symbol_resolve_end_to_end() -> Result<(), String> {
    use sn_lsp::analysis::{
        DocumentState, code_actions_with_only_json, resolve_code_action_in_scope_json,
    };
    use sn_lsp::text_pos::PositionEncoding;
    use sn_lsp::workspace::WorkspaceScope;
    use srx_sn::frontend::FixKind;
    use srx_sn::inspect::RepairItem;
    use std::collections::BTreeMap;

    let uri = "file:///tmp/sn-lsp-ca-ws-resolve.sn";
    let src = "use z::B\nuse a::A\npub fn compute(x: U32) -> U32 ! {} {\n    x + 1\n}\n";
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([("capabilities", Json::obj([]))])),
    ])));
    server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/didOpen")),
        (
            "params",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("version", Json::Number(1)),
                    ("text", Json::s(src)),
                ]),
            )]),
        ),
    ])));

    // 1. codeAction/resolve restores edit for source.organizeImports.
    let ca_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(2)),
            ("method", Json::s("textDocument/codeAction")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    (
                        "context",
                        Json::obj([("only", Json::Array(vec![Json::s("source.organizeImports")]))]),
                    ),
                ]),
            ),
        ])))[0],
    )?;
    let action = ca_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .ok_or("missing organizeImports action")?;
    assert_eq!(
        action
            .get("data")
            .and_then(|d| d.get("uri"))
            .and_then(Json::as_str),
        Some(uri)
    );
    let stripped_action = match action.clone() {
        Json::Object(mut m) => {
            m.remove("edit");
            Json::Object(m)
        }
        other => other,
    };
    let ca_resolved = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(3)),
            ("method", Json::s("codeAction/resolve")),
            ("params", stripped_action),
        ])))[0],
    )?;
    let new_text = ca_resolved
        .get("result")
        .and_then(|r| r.get("edit"))
        .and_then(|e| e.get("changes"))
        .and_then(|c| c.get(uri))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|e| e.get("newText"))
        .and_then(Json::as_str);
    assert_eq!(new_text, Some("use a::A\nuse z::B"));

    // 2. codeAction/resolve handles quickfix actions with data.{uri, line, code, handle}.
    let doc = DocumentState {
        uri: uri.to_owned(),
        path: "/tmp/sn-lsp-ca-ws-resolve.sn".to_owned(),
        version: 1,
        text: "pub fn demo() -> U64 ! {} {\n    0\n}\n".to_owned(),
        content_hash: String::new(),
        position_encoding: PositionEncoding::Utf16,
        diagnostics: Vec::new(),
        repair_items: vec![RepairItem {
            code: "MECH_01".to_owned(),
            fix_kind: FixKind::Mechanical,
            line: 1,
            col: 1,
            fn_name: "demo".to_owned(),
            handle: "h1".to_owned(),
            message: "mechanical fix".to_owned(),
            action: "Add annotation".to_owned(),
            edits: Vec::new(),
        }],
        ast: None,
        ir: None,
    };
    let qf_actions = code_actions_with_only_json(&doc, 0, 5, &["quickfix"]);
    let qf = qf_actions
        .as_array()
        .and_then(|a| a.first())
        .ok_or("missing quickfix action")?;
    assert_eq!(
        qf.get("data")
            .and_then(|d| d.get("uri"))
            .and_then(Json::as_str),
        Some(uri)
    );
    assert_eq!(
        qf.get("data")
            .and_then(|d| d.get("line"))
            .and_then(Json::as_i64),
        Some(0)
    );
    let mut open_docs = BTreeMap::new();
    open_docs.insert(uri.to_owned(), doc);
    let scope = WorkspaceScope {
        open_docs: &open_docs,
        workspace_root: None,
        workspace_folders: &[],
        depot_dir: None,
        position_encoding: PositionEncoding::Utf16,
    };
    let qf_stripped = match qf.clone() {
        Json::Object(mut m) => {
            m.remove("edit");
            Json::Object(m)
        }
        other => other,
    };
    let qf_resolved = resolve_code_action_in_scope_json(&qf_stripped, scope);
    assert_eq!(
        qf_resolved
            .get("data")
            .and_then(|d| d.get("code"))
            .and_then(Json::as_str),
        Some("MECH_01")
    );

    // 3. workspaceSymbol/resolve restores exact location after stripping location.
    let ws_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(4)),
            ("method", Json::s("workspace/symbol")),
            ("params", Json::obj([("query", Json::s("compute"))])),
        ])))[0],
    )?;
    let sym = ws_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .ok_or("missing workspace symbol")?;
    assert_eq!(
        sym.get("data")
            .and_then(|d| d.get("name"))
            .and_then(Json::as_str),
        Some("compute")
    );
    let stripped_sym = match sym.clone() {
        Json::Object(mut m) => {
            m.remove("location");
            Json::Object(m)
        }
        other => other,
    };
    let sym_resolved = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(5)),
            ("method", Json::s("workspaceSymbol/resolve")),
            ("params", stripped_sym),
        ])))[0],
    )?;
    let loc = sym_resolved
        .get("result")
        .and_then(|r| r.get("location"))
        .ok_or("missing resolved location")?;
    assert_eq!(loc.get("uri").and_then(Json::as_str), Some(uri));
    assert_eq!(
        loc.get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Json::as_i64),
        Some(2)
    );
    Ok(())
}

#[test]
fn will_rename_files_updates_imports_and_moniker_identifies_exports_and_imports()
-> Result<(), String> {
    let dir = temp_test_dir("will-rename-moniker");
    let pkg_dir = dir.join("pkg");
    let _ = fs::create_dir_all(pkg_dir.join("src"));
    let pkg_dir = fs::canonicalize(&pkg_dir).unwrap_or(pkg_dir);
    let src_dir = pkg_dir.join("src");
    let _ = fs::write(
        pkg_dir.join("sn.toml"),
        "[package]\nname = \"moniker_demo\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n",
    );
    let helper_path = src_dir.join("helper.sn");
    let math_path = src_dir.join("math_util.sn");
    let main_path = src_dir.join("main.sn");
    let helper_src = "\
pub fn calc(x: U32) -> U32 ! {} {
    x + 1
}
fn internal(x: U32) -> U32 ! {} {
    x
}
";
    let main_src = "\
use helper::calc
// helper::calc in comment must stay untouched
pub fn run(x: U32) -> U32 ! {} {
    let _msg: Str = \"helper::calc\"
    calc(x) + helper::calc(x)
}
";
    let _ = fs::write(&helper_path, helper_src);
    let _ = fs::write(&main_path, main_src);
    let helper_uri = sn_lsp::workspace::path_to_file_uri(&helper_path);
    let math_uri = sn_lsp::workspace::path_to_file_uri(&math_path);
    let main_uri = sn_lsp::workspace::path_to_file_uri(&main_path);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        (
            "params",
            Json::obj([
                (
                    "rootUri",
                    Json::s(sn_lsp::workspace::path_to_file_uri(&pkg_dir)),
                ),
                ("capabilities", Json::obj([])),
            ]),
        ),
    ])));
    for (uri, text) in [(&helper_uri, helper_src), (&main_uri, main_src)] {
        server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("version", Json::Number(1)),
                        ("text", Json::s(text)),
                    ]),
                )]),
            ),
        ])));
    }

    // 1. workspace/willRenameFiles rewrites `use helper::calc` and `helper::calc(x)` only.
    let wr_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(2)),
            ("method", Json::s("workspace/willRenameFiles")),
            (
                "params",
                Json::obj([(
                    "files",
                    Json::Array(vec![Json::obj([
                        ("oldUri", Json::s(&helper_uri)),
                        ("newUri", Json::s(&math_uri)),
                    ])]),
                )]),
            ),
        ])))[0],
    )?;
    let edits = wr_resp
        .get("result")
        .and_then(|r| r.get("changes"))
        .and_then(|c| c.get(&main_uri))
        .and_then(Json::as_array)
        .ok_or("missing willRenameFiles edits for main.sn")?;
    assert_eq!(
        edits.len(),
        2,
        "expected 2 edits (use + call), got: {edits:?}"
    );
    let lines: Vec<Option<i64>> = edits
        .iter()
        .map(|e| {
            e.get("range")
                .and_then(|r| r.get("start"))
                .and_then(|s| s.get("line"))
                .and_then(Json::as_i64)
        })
        .collect();
    assert_eq!(lines, vec![Some(0), Some(4)]);
    for e in edits {
        assert_eq!(e.get("newText").and_then(Json::as_str), Some("math_util"));
    }

    // 2. textDocument/moniker reports export, local, and import identities.
    let get_moniker =
        |srv: &mut LspServer, id: i64, uri: &str, line: i64, ch: i64| -> Result<Json, String> {
            let resp = json::parse_json(
                &srv.handle_message(&json::to_json_string(&Json::obj([
                    ("jsonrpc", Json::s("2.0")),
                    ("id", Json::Number(id)),
                    ("method", Json::s("textDocument/moniker")),
                    (
                        "params",
                        Json::obj([
                            ("textDocument", Json::obj([("uri", Json::s(uri))])),
                            (
                                "position",
                                Json::obj([
                                    ("line", Json::Number(line)),
                                    ("character", Json::Number(ch)),
                                ]),
                            ),
                        ]),
                    ),
                ])))[0],
            )?;
            resp.get("result")
                .and_then(Json::as_array)
                .and_then(|a| a.first())
                .cloned()
                .ok_or_else(|| format!("missing moniker at {uri}:{line}:{ch}"))
        };

    let exp = get_moniker(&mut server, 3, &helper_uri, 0, 8)?;
    assert_eq!(exp.get("scheme").and_then(Json::as_str), Some("shulni"));
    assert_eq!(
        exp.get("identifier").and_then(Json::as_str),
        Some("moniker_demo::helper::calc")
    );
    assert_eq!(exp.get("kind").and_then(Json::as_str), Some("export"));
    assert_eq!(exp.get("unique").and_then(Json::as_str), Some("scheme"));

    let loc = get_moniker(&mut server, 4, &helper_uri, 3, 4)?;
    assert_eq!(
        loc.get("identifier").and_then(Json::as_str),
        Some("moniker_demo::helper::internal")
    );
    assert_eq!(loc.get("kind").and_then(Json::as_str), Some("local"));
    assert_eq!(loc.get("unique").and_then(Json::as_str), Some("document"));

    let imp = get_moniker(&mut server, 5, &main_uri, 4, 5)?;
    assert_eq!(
        imp.get("identifier").and_then(Json::as_str),
        Some("moniker_demo::helper::calc")
    );
    assert_eq!(imp.get("kind").and_then(Json::as_str), Some("import"));
    assert_eq!(imp.get("unique").and_then(Json::as_str), Some("scheme"));

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn will_save_and_will_save_wait_until_organize_imports_losslessly() -> Result<(), String> {
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(1)),
        ("method", Json::s("initialize")),
        ("params", Json::obj([("capabilities", Json::obj([]))])),
    ])));

    let clean_uri = "file:///tmp/sn-lsp-willsave-clean.sn";
    let clean_src = "use z::B\nuse a::A\nuse a::A\npub fn f() -> U32 ! {} { 1 }\n";
    let comment_uri = "file:///tmp/sn-lsp-willsave-comment.sn";
    let comment_src = "use z::B\n// keep comment\nuse a::A\npub fn f() -> U32 ! {} { 1 }\n";
    for (uri, src) in [(clean_uri, clean_src), (comment_uri, comment_src)] {
        server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(uri)),
                        ("version", Json::Number(1)),
                        ("text", Json::s(src)),
                    ]),
                )]),
            ),
        ])));
    }

    let ws_out = server.handle_message(&json::to_json_string(&Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/willSave")),
        (
            "params",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(clean_uri))])),
                ("reason", Json::Number(1)),
            ]),
        ),
    ])));
    assert!(ws_out.is_empty());

    let wait_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(2)),
            ("method", Json::s("textDocument/willSaveWaitUntil")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(clean_uri))])),
                    ("reason", Json::Number(1)),
                ]),
            ),
        ])))[0],
    )?;
    let new_text = wait_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|e| e.get("newText"))
        .and_then(Json::as_str);
    assert_eq!(new_text, Some("use a::A\nuse z::B"));

    let comment_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(3)),
            ("method", Json::s("textDocument/willSaveWaitUntil")),
            (
                "params",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(comment_uri))])),
                    ("reason", Json::Number(1)),
                ]),
            ),
        ])))[0],
    )?;
    assert_eq!(
        comment_resp
            .get("result")
            .and_then(Json::as_array)
            .map(<[_]>::len),
        Some(0)
    );

    let missing_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("id", Json::Number(4)),
            ("method", Json::s("textDocument/willSaveWaitUntil")),
            (
                "params",
                Json::obj([
                    (
                        "textDocument",
                        Json::obj([("uri", Json::s("file:///tmp/missing.sn"))]),
                    ),
                    ("reason", Json::Number(1)),
                ]),
            ),
        ])))[0],
    )?;
    assert_eq!(
        missing_resp
            .get("result")
            .and_then(Json::as_array)
            .map(<[_]>::len),
        Some(0)
    );
    Ok(())
}

#[test]
fn lsp_binary_sanitizes_secret_stderr_enforces_arg_bounds_and_rejects_non_utf8()
-> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-lsp");

    let evil_prof = "\x1b[31m\r\u{202E}SRX-PQC-SK1:lsp_canary_777";
    let bad = Command::new(bin)
        .args(["--profile", evil_prof])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(bad.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(!stderr.contains('\x1b'));
    assert!(!stderr.contains('\r'));
    assert!(!stderr.contains('\u{202E}'));
    assert!(!stderr.contains("lsp_canary_777"));

    let split_prof = "SRX-PQC-\x1b[31mSK1:split_lsp_ansi SRX-PQC-\u{009B}31mSK1:split_lsp_c1";
    let split_bad = Command::new(bin)
        .args(["--profile", split_prof])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(split_bad.status.code(), Some(2));
    let split_stderr = String::from_utf8_lossy(&split_bad.stderr);
    assert!(!split_stderr.contains('\x1b'));
    assert!(!split_stderr.contains('\u{009B}'));
    assert!(!split_stderr.contains("split_lsp_ansi"));
    assert!(!split_stderr.contains("split_lsp_c1"));
    assert!(split_stderr.contains("[REDACTED:K-INV-12]"));

    let over_depot = "d".repeat(4_097);
    let long_depot = Command::new(bin)
        .args(["--depot", &over_depot])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(long_depot.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&long_depot.stderr).contains("exceeds maximum length"));

    let many_args: Vec<String> = (0..65).map(|i| format!("arg{i}")).collect();
    let too_many = Command::new(bin)
        .args(&many_args)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(too_many.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&too_many.stderr).contains("Too many CLI arguments"));

    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;

        let non_utf8 = OsString::from_vec(vec![0xFF, 0xFE]);
        let res = Command::new(bin)
            .arg(non_utf8)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(res.status.code(), Some(2));
        assert!(
            String::from_utf8_lossy(&res.stderr).contains("CLI arguments must be valid UTF-8.")
        );
    }
    Ok(())
}
