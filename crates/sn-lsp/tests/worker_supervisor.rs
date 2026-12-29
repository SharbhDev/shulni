//! Integration tests for [`sn_lsp::worker_client::WorkerSupervisor`] circuit breaker
//! and overlay replay (`ADR-0009`).

use sn_lsp::worker_client::{WorkerClientConfig, WorkerSupervisor};
use std::path::PathBuf;

#[test]
fn supervisor_restarts_three_times_replaying_overlays_then_degrades_on_fourth_crash()
-> Result<(), String> {
    let mut sup = WorkerSupervisor::new(WorkerClientConfig {
        base_backoff_ms: 0,
        max_restarts: 3,
        ..WorkerClientConfig::default()
    });
    let path = "virtual/replay.sn";
    let src = "pub fn ping(x: U64) -> U64 ! {} {\n    x + 1\n}\n";

    let ov = sup.overlay_update(path, 1, src)?;
    assert_eq!(ov.get("ok").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(sup.restart_count(), 0);
    assert!(!sup.is_degraded());

    // Crashes 1, 2, and 3 must auto-restart, replay the overlay, and answer hover/diagnostics.
    for expected_restarts in 1..=3 {
        sup.terminate_child();
        let hover = sup.lsp_query("hover", path, 0, 8, Some(1))?;
        assert_eq!(
            hover.get("ok").and_then(|v| v.as_bool()),
            Some(true),
            "crash #{expected_restarts} hover failed: {hover:?}"
        );
        let contents = hover
            .get("payload")
            .and_then(|p| p.get("contents"))
            .and_then(|c| c.as_str())
            .unwrap_or("");
        assert!(
            contents.contains("fn ping("),
            "overlay was not replayed on restart #{expected_restarts}: {hover:?}"
        );
        assert_eq!(sup.restart_count(), expected_restarts);
        assert!(!sup.is_degraded());
    }

    // 4th crash exhausts max-3 restarts and degrades cleanly to read-only diagnostics.
    sup.terminate_child();
    let degraded = sup.lsp_query("diagnostics", path, 0, 0, Some(1))?;
    assert_eq!(degraded.get("ok").and_then(|v| v.as_bool()), Some(false));
    assert_eq!(
        degraded
            .get("payload")
            .and_then(|p| p.get("degraded"))
            .and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        degraded
            .get("payload")
            .and_then(|p| p.get("read_only"))
            .and_then(|v| v.as_bool()),
        Some(true)
    );
    let diag_code = degraded
        .get("diagnostics")
        .and_then(|d| d.as_array())
        .and_then(|a| a.first())
        .and_then(|d| d.get("code"))
        .and_then(|c| c.as_str());
    assert_eq!(diag_code, Some("LSP_WORKER_DEGRADED"));
    assert_eq!(sup.restart_count(), 3);
    assert!(sup.is_degraded());
    Ok(())
}

#[test]
fn supervisor_rejects_invalid_binary_and_degrades_cleanly() -> Result<(), String> {
    let mut sup = WorkerSupervisor::new(WorkerClientConfig {
        bin: Some(PathBuf::from("/nonexistent-srx-sn-worker-binary")),
        base_backoff_ms: 0,
        max_restarts: 3,
        ..WorkerClientConfig::default()
    });
    let resp = sup.check("virtual/missing.sn")?;
    assert_eq!(resp.get("ok").and_then(|v| v.as_bool()), Some(false));
    assert!(sup.is_degraded());
    assert_eq!(sup.restart_count(), 3);
    let code = resp
        .get("diagnostics")
        .and_then(|d| d.as_array())
        .and_then(|a| a.first())
        .and_then(|d| d.get("code"))
        .and_then(|c| c.as_str());
    assert_eq!(code, Some("LSP_WORKER_DEGRADED"));
    Ok(())
}

#[test]
fn lsp_server_with_worker_syncs_overlays_serves_hover_and_diagnostics() -> Result<(), String> {
    use sn_lsp::json::{self, Json};
    use sn_lsp::{LspProfile, LspServer};

    let mut server = LspServer::with_worker(
        LspProfile::HostOsSlab,
        None,
        WorkerClientConfig {
            base_backoff_ms: 0,
            max_restarts: 3,
            ..WorkerClientConfig::default()
        },
    );
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    assert!(!server.handle_message(init).is_empty());

    let uri = "file:///virtual/calc.sn";
    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","version":1,"text":"pub fn calc(x: U32) -> U32 ! {{}} {{\n    x + 1\n}}\n"}}}}}}"#
    );
    let open_out = server.handle_message(&open);
    assert_eq!(open_out.len(), 1);
    let open_diag = json::parse_json(&open_out[0])?;
    let diags = open_diag
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing diagnostics array")?;
    assert!(diags.is_empty(), "expected clean open diags, got {diags:?}");

    let hover_req = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":0,"character":8}}}}}}"#
    );
    let hover_out = server.handle_message(&hover_req);
    let hover_val = json::parse_json(&hover_out[0])?;
    let md = hover_val
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(|c| c.get("value"))
        .and_then(Json::as_str)
        .unwrap_or("");
    assert!(
        md.contains("fn calc("),
        "expected worker hover for calc, got {hover_val:?}"
    );

    let sel_req = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/selectionRange","params":{{"textDocument":{{"uri":"{uri}"}},"positions":[{{"line":0,"character":8}}]}}}}"#
    );
    let sel_out = server.handle_message(&sel_req);
    let sel_val = json::parse_json(&sel_out[0])?;
    let sel_arr = sel_val
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing selectionRange array")?;
    assert!(!sel_arr.is_empty(), "expected non-empty selectionRange");

    let bad_change = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{uri}","version":2}},"contentChanges":[{{"text":"pub fn calc() -> U32 ! {{}} {{\n    let x: U32 = true\n    x\n}}\n"}}]}}}}"#
    );
    let change_out = server.handle_message(&bad_change);
    let change_diag = json::parse_json(&change_out[0])?;
    let bad_diags = change_diag
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .ok_or("missing change diagnostics")?;
    assert!(
        !bad_diags.is_empty(),
        "expected worker type error diagnostic"
    );
    Ok(())
}

#[test]
fn lsp_server_with_worker_restarts_three_times_then_emits_degraded_diagnostic() -> Result<(), String>
{
    use sn_lsp::json::{self, Json};
    use sn_lsp::{LspProfile, LspServer};

    let mut server = LspServer::with_worker(
        LspProfile::HostOsSlab,
        None,
        WorkerClientConfig {
            base_backoff_ms: 5,
            max_restarts: 3,
            ..WorkerClientConfig::default()
        },
    );
    let uri = "file:///virtual/resilience.sn";
    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","version":1,"text":"pub fn ok(x: U64) -> U64 ! {{}} {{\n    x\n}}\n"}}}}}}"#
    );
    let _ = server.handle_message(&open);
    assert_eq!(server.worker_restart_count(), 0);
    assert!(!server.worker_is_degraded());

    let hover_req = format!(
        r#"{{"jsonrpc":"2.0","id":10,"method":"textDocument/hover","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":0,"character":7}}}}}}"#
    );
    for expected in 1..=3 {
        server.terminate_worker();
        let out = server.handle_message(&hover_req);
        let parsed = json::parse_json(&out[0])?;
        let md = parsed
            .get("result")
            .and_then(|r| r.get("contents"))
            .and_then(|c| c.get("value"))
            .and_then(Json::as_str)
            .unwrap_or("");
        assert!(
            md.contains("fn ok("),
            "restart #{expected} hover failed: {parsed:?}"
        );
        assert_eq!(server.worker_restart_count(), expected);
        assert!(!server.worker_is_degraded());
    }

    // 4th crash enters degraded read-only mode and publishes LSP_WORKER_DEGRADED.
    server.terminate_worker();
    let change = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{uri}","version":2}},"contentChanges":[{{"text":"pub fn ok(x: U64) -> U64 ! {{}} {{\n    x + 1\n}}\n"}}]}}}}"#
    );
    let change_out = server.handle_message(&change);
    let parsed = json::parse_json(&change_out[0])?;
    let code = parsed
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|d| d.get("code"))
        .and_then(Json::as_str);
    assert_eq!(code, Some("LSP_WORKER_DEGRADED"));
    assert!(server.worker_is_degraded());

    let after_hover = server.handle_message(&hover_req);
    let after_parsed = json::parse_json(&after_hover[0])?;
    assert_eq!(after_parsed.get("result"), Some(&Json::Null));
    Ok(())
}

#[test]
fn lsp_server_with_worker_delegates_type_def_impl_call_hierarchy_and_pull_diagnostics()
-> Result<(), String> {
    use sn_lsp::json::{self, Json};
    use sn_lsp::{LspProfile, LspServer};

    let mut server = LspServer::with_worker(
        LspProfile::HostOsSlab,
        None,
        WorkerClientConfig {
            base_backoff_ms: 0,
            max_restarts: 3,
            ..WorkerClientConfig::default()
        },
    );
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    assert!(!server.handle_message(init).is_empty());

    let uri = "file:///virtual/hierarchy.sn";
    let src = "pub struct Widget {\n    val: U32,\n}\n\npub interface Renderable {\n    fn render(self: Widget) -> U32 ! {}\n}\n\nimpl Renderable for Widget {\n    fn render(self: Widget) -> U32 ! {} {\n        self.val\n    }\n}\n\npub fn inner_step(w: Widget) -> U32 ! {} {\n    w.val\n}\n\npub fn outer_call(w: Widget) -> U32 ! {} {\n    inner_step(w)\n}\n";
    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","version":1,"text":{}}}}}}}"#,
        json::to_json_string(&Json::s(src))
    );
    let _ = server.handle_message(&open);

    // Second doc with an undeclared effect leak for pull/workspace diagnostics.
    let err_uri = "file:///virtual/err_pull.sn";
    let err_src = "extern fn io_ping(code: U32) -> Unit ! {Io}\npub fn leaky(c: U32) -> Unit ! {} {\n    io_ping(c)\n}\n";
    let open_err = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{err_uri}","version":1,"text":{}}}}}}}"#,
        json::to_json_string(&Json::s(err_src))
    );
    let _ = server.handle_message(&open_err);

    // 1. textDocument/typeDefinition on `Widget` in `inner_step`.
    let td_req = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/typeDefinition","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":14,"character":21}}}}}}"#
    );
    let td_resp = json::parse_json(&server.handle_message(&td_req)[0])?;
    let td_line = td_resp
        .get("result")
        .and_then(|r| r.get("range"))
        .and_then(|r| r.get("start"))
        .and_then(|s| s.get("line"))
        .and_then(Json::as_i64);
    assert_eq!(
        td_line,
        Some(0),
        "expected typeDefinition at line 0: {td_resp:?}"
    );

    // 2. textDocument/implementation on `Renderable`.
    let impl_req = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/implementation","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":4,"character":15}}}}}}"#
    );
    let impl_resp = json::parse_json(&server.handle_message(&impl_req)[0])?;
    let impl_arr = impl_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing implementation array")?;
    assert!(
        !impl_arr.is_empty(),
        "expected non-empty implementation result: {impl_resp:?}"
    );
    let impl_line = impl_arr[0]
        .get("range")
        .and_then(|r| r.get("start"))
        .and_then(|s| s.get("line"))
        .and_then(Json::as_i64);
    assert_eq!(impl_line, Some(8), "expected impl at line 8: {impl_resp:?}");

    // 3. textDocument/prepareCallHierarchy on `inner_step`.
    let prep_req = format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"textDocument/prepareCallHierarchy","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":14,"character":8}}}}}}"#
    );
    let prep_resp = json::parse_json(&server.handle_message(&prep_req)[0])?;
    let inner_item = prep_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .ok_or("missing prepareCallHierarchy item")?;
    assert_eq!(
        inner_item.get("name").and_then(Json::as_str),
        Some("inner_step")
    );
    assert_eq!(inner_item.get("kind").and_then(Json::as_i64), Some(12));

    // 4. callHierarchy/incomingCalls on `inner_step` -> `outer_call`.
    let in_req = format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"callHierarchy/incomingCalls","params":{{"item":{}}}}}"#,
        json::to_json_string(inner_item)
    );
    let in_resp = json::parse_json(&server.handle_message(&in_req)[0])?;
    let from_name = in_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|c| c.get("from"))
        .and_then(|f| f.get("name"))
        .and_then(Json::as_str);
    assert_eq!(
        from_name,
        Some("outer_call"),
        "expected incoming caller outer_call: {in_resp:?}"
    );

    // 5. callHierarchy/outgoingCalls on `outer_call` -> `inner_step`.
    let prep_outer_req = format!(
        r#"{{"jsonrpc":"2.0","id":6,"method":"textDocument/prepareCallHierarchy","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":18,"character":8}}}}}}"#
    );
    let prep_outer_resp = json::parse_json(&server.handle_message(&prep_outer_req)[0])?;
    let outer_item = prep_outer_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .ok_or("missing outer prepareCallHierarchy item")?;
    let out_req = format!(
        r#"{{"jsonrpc":"2.0","id":7,"method":"callHierarchy/outgoingCalls","params":{{"item":{}}}}}"#,
        json::to_json_string(outer_item)
    );
    let out_resp = json::parse_json(&server.handle_message(&out_req)[0])?;
    let to_name = out_resp
        .get("result")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|c| c.get("to"))
        .and_then(|t| t.get("name"))
        .and_then(Json::as_str);
    assert_eq!(
        to_name,
        Some("inner_step"),
        "expected outgoing callee inner_step: {out_resp:?}"
    );

    // 6. textDocument/diagnostic and workspace/diagnostic return live worker diagnostics.
    let pull_req = format!(
        r#"{{"jsonrpc":"2.0","id":8,"method":"textDocument/diagnostic","params":{{"textDocument":{{"uri":"{err_uri}"}}}}}}"#
    );
    let pull_resp = json::parse_json(&server.handle_message(&pull_req)[0])?;
    let pull_code = pull_resp
        .get("result")
        .and_then(|r| r.get("items"))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|d| d.get("code"))
        .and_then(Json::as_str);
    assert_eq!(
        pull_code,
        Some("EFF_LEAK"),
        "expected EFF_LEAK pull diag: {pull_resp:?}"
    );

    let ws_req = r#"{"jsonrpc":"2.0","id":9,"method":"workspace/diagnostic","params":{}}"#;
    let ws_resp = json::parse_json(&server.handle_message(ws_req)[0])?;
    let ws_items = ws_resp
        .get("result")
        .and_then(|r| r.get("items"))
        .and_then(Json::as_array)
        .ok_or("missing workspace/diagnostic items")?;
    let err_report = ws_items
        .iter()
        .find(|r| r.get("uri").and_then(Json::as_str) == Some(err_uri))
        .ok_or("missing err_uri in workspace/diagnostic")?;
    let ws_code = err_report
        .get("items")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|d| d.get("code"))
        .and_then(Json::as_str);
    assert_eq!(
        ws_code,
        Some("EFF_LEAK"),
        "expected EFF_LEAK in workspace/diagnostic: {ws_resp:?}"
    );

    // Exhaust restart budget (4 crashes) and confirm safe degraded behavior across all endpoints.
    for _ in 0..4 {
        server.terminate_worker();
        let _ = server.handle_message(&pull_req);
    }
    assert!(server.worker_is_degraded());

    let deg_pull = json::parse_json(&server.handle_message(&pull_req)[0])?;
    let deg_pull_code = deg_pull
        .get("result")
        .and_then(|r| r.get("items"))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|d| d.get("code"))
        .and_then(Json::as_str);
    assert_eq!(deg_pull_code, Some("LSP_WORKER_DEGRADED"));

    let deg_ws = json::parse_json(&server.handle_message(ws_req)[0])?;
    let deg_ws_code = deg_ws
        .get("result")
        .and_then(|r| r.get("items"))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|r| r.get("items"))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|d| d.get("code"))
        .and_then(Json::as_str);
    assert_eq!(deg_ws_code, Some("LSP_WORKER_DEGRADED"));

    assert_eq!(
        json::parse_json(&server.handle_message(&td_req)[0])?.get("result"),
        Some(&Json::Null)
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&impl_req)[0])?.get("result"),
        Some(&Json::Array(Vec::new()))
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&prep_req)[0])?.get("result"),
        Some(&Json::Array(Vec::new()))
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&in_req)[0])?.get("result"),
        Some(&Json::Array(Vec::new()))
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&out_req)[0])?.get("result"),
        Some(&Json::Array(Vec::new()))
    );
    Ok(())
}

#[test]
fn lsp_server_with_worker_delegates_definition_declaration_symbols_and_formatting()
-> Result<(), String> {
    use sn_lsp::json::{self, Json};
    use sn_lsp::{LspProfile, LspServer};

    let mut server = LspServer::with_worker(
        LspProfile::HostOsSlab,
        None,
        WorkerClientConfig {
            base_backoff_ms: 0,
            max_restarts: 3,
            ..WorkerClientConfig::default()
        },
    );
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}"#;
    let _ = server.handle_message(init);

    let uri = "file:///virtual/fmt_syms.sn";
    let src = "const K: U32 = 7\nstruct Point { x: U32 }\nextern fn ext_op(v: U32) -> U32 ! {Io}\npub fn helper(x: U32) -> U32 ! {} { x + K }\npub fn entry(p: Point) -> U32 ! {Io} { ext_op(helper(p.x)) }\n";
    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","version":1,"text":{}}}}}}}"#,
        json::to_json_string(&Json::s(src))
    );
    let _ = server.handle_message(&open);

    // 1. textDocument/documentSymbol
    let sym_req = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/documentSymbol","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#
    );
    let sym_resp = json::parse_json(&server.handle_message(&sym_req)[0])?;
    let syms = sym_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing documentSymbol array")?;
    assert!(syms.len() >= 5, "expected >= 5 symbols: {syms:?}");
    assert!(
        syms.iter()
            .any(|s| s.get("name").and_then(Json::as_str) == Some("Point"))
    );
    assert!(
        syms.iter()
            .any(|s| s.get("name").and_then(Json::as_str) == Some("ext_op"))
    );
    assert!(
        syms.iter()
            .any(|s| s.get("name").and_then(Json::as_str) == Some("K"))
    );

    // 2. textDocument/definition on `helper` call inside `entry`.
    let def_req = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/definition","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":4,"character":47}}}}}}"#
    );
    let def_resp = json::parse_json(&server.handle_message(&def_req)[0])?;
    let def_line = def_resp
        .get("result")
        .and_then(|r| r.get("range"))
        .and_then(|r| r.get("start"))
        .and_then(|s| s.get("line"))
        .and_then(Json::as_i64);
    assert_eq!(def_line, Some(3), "expected helper at line 3: {def_resp:?}");

    // 3. textDocument/declaration on `ext_op` call inside `entry`.
    let decl_req = format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"textDocument/declaration","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":4,"character":40}}}}}}"#
    );
    let decl_resp = json::parse_json(&server.handle_message(&decl_req)[0])?;
    let decl_line = decl_resp
        .get("result")
        .and_then(|r| r.get("range"))
        .and_then(|r| r.get("start"))
        .and_then(|s| s.get("line"))
        .and_then(Json::as_i64);
    assert_eq!(
        decl_line,
        Some(2),
        "expected ext_op at line 2: {decl_resp:?}"
    );

    // 4. textDocument/formatting returns one edit with canonical .sn output.
    let fmt_req = format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"textDocument/formatting","params":{{"textDocument":{{"uri":"{uri}"}},"options":{{"tabSize":4,"insertSpaces":true}}}}}}"#
    );
    let fmt_resp = json::parse_json(&server.handle_message(&fmt_req)[0])?;
    let edits = fmt_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing formatting array")?;
    assert_eq!(edits.len(), 1, "expected 1 format edit: {fmt_resp:?}");
    let new_text = edits[0]
        .get("newText")
        .and_then(Json::as_str)
        .ok_or("missing formatting newText")?;
    assert_ne!(new_text, src);
    assert!(new_text.contains("pub fn helper"));

    // 5. Degraded mode returns empty arrays / null safely.
    for _ in 0..4 {
        server.terminate_worker();
        let _ = server.handle_message(&sym_req);
    }
    assert!(server.worker_is_degraded());
    let sym_deg = json::parse_json(&server.handle_message(&sym_req)[0])?;
    assert_eq!(
        sym_deg
            .get("result")
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(0)
    );
    let def_deg = json::parse_json(&server.handle_message(&def_req)[0])?;
    assert_eq!(def_deg.get("result"), Some(&Json::Null));
    let decl_deg = json::parse_json(&server.handle_message(&decl_req)[0])?;
    assert_eq!(decl_deg.get("result"), Some(&Json::Null));
    let fmt_deg = json::parse_json(&server.handle_message(&fmt_req)[0])?;
    assert_eq!(
        fmt_deg
            .get("result")
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(0)
    );
    Ok(())
}

#[test]
fn lsp_server_with_worker_delegates_references_signature_completion_and_code_actions()
-> Result<(), String> {
    use sn_lsp::json::{self, Json};
    use sn_lsp::{LspProfile, LspServer};

    let mut server = LspServer::with_worker(
        LspProfile::HostOsSlab,
        None,
        WorkerClientConfig {
            base_backoff_ms: 0,
            max_restarts: 3,
            ..WorkerClientConfig::default()
        },
    );
    let _ = server.handle_message(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);

    let uri = "file:///virtual/queries13.sn";
    let src = "pub fn add_pair(a: U32, b: U32) -> U32 ! {} { a + b }\npub fn caller(x: U32) -> U32 ! {} { add_pair(x, add_pair(1, 2)) }\n";
    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","version":1,"text":{}}}}}}}"#,
        json::to_json_string(&Json::s(src))
    );
    let _ = server.handle_message(&open);

    // 1. textDocument/references on `add_pair` -> >= 3 locations.
    let ref_req = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/references","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":0,"character":8}},"context":{{"includeDeclaration":true}}}}}}"#
    );
    let ref_resp = json::parse_json(&server.handle_message(&ref_req)[0])?;
    let ref_len = ref_resp
        .get("result")
        .and_then(Json::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    assert!(ref_len >= 3, "expected >= 3 refs: {ref_resp:?}");

    // 2. textDocument/signatureHelp inside `add_pair(x, ` (second arg).
    let sig_req = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/signatureHelp","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":1,"character":49}}}}}}"#
    );
    let sig_resp = json::parse_json(&server.handle_message(&sig_req)[0])?;
    let sig_res = sig_resp
        .get("result")
        .ok_or("missing signatureHelp result")?;
    assert_eq!(
        sig_res.get("activeParameter").and_then(Json::as_i64),
        Some(1),
        "expected activeParameter=1: {sig_resp:?}"
    );
    let sig_label = sig_res
        .get("signatures")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|s| s.get("label"))
        .and_then(Json::as_str)
        .unwrap_or("");
    assert!(
        sig_label.contains("add_pair"),
        "expected add_pair signature: {sig_label}"
    );

    // 3. textDocument/completion on prefix `add_`.
    let comp_req = format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"textDocument/completion","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":1,"character":40}}}}}}"#
    );
    let comp_resp = json::parse_json(&server.handle_message(&comp_req)[0])?;
    let comp_items = comp_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing completion array")?;
    assert!(
        comp_items
            .iter()
            .any(|i| i.get("label").and_then(Json::as_str) == Some("add_pair")),
        "missing add_pair in completion: {comp_resp:?}"
    );

    // 4. textDocument/codeAction on `let mut y: U64 = x`.
    let mut_uri = "file:///virtual/mut_fix.sn";
    let mut_src = "pub fn bad_mut(x: U64) -> U64 ! {} {\n    let mut y: U64 = x\n    y\n}\n";
    let open_mut = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{mut_uri}","version":1,"text":{}}}}}}}"#,
        json::to_json_string(&Json::s(mut_src))
    );
    let _ = server.handle_message(&open_mut);
    let ca_req = format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"textDocument/codeAction","params":{{"textDocument":{{"uri":"{mut_uri}"}},"range":{{"start":{{"line":1,"character":0}},"end":{{"line":1,"character":20}}}},"context":{{"diagnostics":[],"only":["quickfix"]}}}}}}"#
    );
    let ca_resp = json::parse_json(&server.handle_message(&ca_req)[0])?;
    let actions = ca_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing codeAction array")?;
    assert!(!actions.is_empty(), "expected quickfix action: {ca_resp:?}");
    assert_eq!(
        actions[0].get("kind").and_then(Json::as_str),
        Some("quickfix")
    );
    assert!(actions[0].get("edit").is_some());

    // 5. Degraded mode returns empty arrays / null safely.
    for _ in 0..4 {
        server.terminate_worker();
        let _ = server.handle_message(&ref_req);
    }
    assert!(server.worker_is_degraded());
    assert_eq!(
        json::parse_json(&server.handle_message(&ref_req)[0])?
            .get("result")
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(0)
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&sig_req)[0])?.get("result"),
        Some(&Json::Null)
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&comp_req)[0])?
            .get("result")
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(0)
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&ca_req)[0])?
            .get("result")
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(0)
    );
    Ok(())
}

#[test]
fn lsp_server_delegates_highlight_folding_linked_rename_and_will_save_to_worker()
-> Result<(), String> {
    use sn_lsp::json::{self, Json};
    use sn_lsp::{LspProfile, LspServer};

    let mut server = LspServer::with_worker(
        LspProfile::HostOsSlab,
        None,
        WorkerClientConfig {
            base_backoff_ms: 0,
            max_restarts: 3,
            ..WorkerClientConfig::default()
        },
    );
    let _ = server.handle_message(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{}}"#);
    let uri = "file:///virtual/slice14.sn";
    let src = "// comment line 1\n// comment line 2\npub fn helper(x: U32) -> U32 ! {} {\n    let y: U32 = x\n    y = x\n    y\n}\npub fn caller(v: U32) -> U32 ! {} {\n    helper(v)\n}\n";
    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","version":1,"text":{}}}}}}}"#,
        json::to_json_string(&Json::s(src))
    );
    let _ = server.handle_message(&open);

    // 1. textDocument/documentHighlight on `y` (line 3, col 8): 2 Write + 1 Read.
    let hl_req = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"textDocument/documentHighlight","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":3,"character":8}}}}}}"#
    );
    let hl_resp = json::parse_json(&server.handle_message(&hl_req)[0])?;
    let hl_arr = hl_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing documentHighlight array")?;
    assert_eq!(hl_arr.len(), 3, "expected 3 highlights: {hl_resp:?}");
    assert!(
        hl_arr
            .iter()
            .any(|h| h.get("kind").and_then(Json::as_i64) == Some(3))
    );
    assert!(
        hl_arr
            .iter()
            .any(|h| h.get("kind").and_then(Json::as_i64) == Some(2))
    );

    // 2. textDocument/foldingRange finds comment block and function region.
    let fold_req = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/foldingRange","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#
    );
    let fold_resp = json::parse_json(&server.handle_message(&fold_req)[0])?;
    let folds = fold_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing foldingRange array")?;
    assert!(
        folds
            .iter()
            .any(|f| f.get("kind").and_then(Json::as_str) == Some("comment"))
    );
    assert!(
        folds
            .iter()
            .any(|f| f.get("kind").and_then(Json::as_str) == Some("region"))
    );

    // 3. textDocument/linkedEditingRange on `helper` (line 2, col 8).
    let linked_req = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/linkedEditingRange","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":2,"character":8}}}}}}"#
    );
    let linked_resp = json::parse_json(&server.handle_message(&linked_req)[0])?;
    let linked_ranges = linked_resp
        .get("result")
        .and_then(|r| r.get("ranges"))
        .and_then(Json::as_array)
        .ok_or("missing linkedEditingRange ranges")?;
    assert_eq!(linked_ranges.len(), 2, "expected 2 linked ranges");

    // 4. textDocument/prepareRename allows `helper`, rejects keyword `pub`.
    let prep_ok_req = format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"textDocument/prepareRename","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":2,"character":8}}}}}}"#
    );
    let prep_ok = json::parse_json(&server.handle_message(&prep_ok_req)[0])?;
    assert_eq!(
        prep_ok
            .get("result")
            .and_then(|r| r.get("placeholder"))
            .and_then(Json::as_str),
        Some("helper")
    );
    let prep_bad_req = format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"textDocument/prepareRename","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":2,"character":1}}}}}}"#
    );
    let prep_bad = json::parse_json(&server.handle_message(&prep_bad_req)[0])?;
    assert_eq!(prep_bad.get("result"), Some(&Json::Null));

    // 5. textDocument/rename returns edits on valid newName, -32602 on keyword/invalid newName.
    let ren_ok_req = format!(
        r#"{{"jsonrpc":"2.0","id":6,"method":"textDocument/rename","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":2,"character":8}},"newName":"renamed_fn"}}}}"#
    );
    let ren_ok = json::parse_json(&server.handle_message(&ren_ok_req)[0])?;
    let ren_edits = ren_ok
        .get("result")
        .and_then(|r| r.get("changes"))
        .and_then(|c| c.get(uri))
        .and_then(Json::as_array)
        .ok_or("missing rename edits")?;
    assert_eq!(ren_edits.len(), 2, "expected 2 rename edits: {ren_ok:?}");

    for bad_name in ["fn", "123bad"] {
        let ren_bad_req = format!(
            r#"{{"jsonrpc":"2.0","id":7,"method":"textDocument/rename","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":2,"character":8}},"newName":"{bad_name}"}}}}"#
        );
        let ren_bad = json::parse_json(&server.handle_message(&ren_bad_req)[0])?;
        assert_eq!(
            ren_bad
                .get("error")
                .and_then(|e| e.get("code"))
                .and_then(Json::as_i64),
            Some(-32602),
            "expected -32602 for bad newName '{bad_name}': {ren_bad:?}"
        );
    }

    // 6. textDocument/willSaveWaitUntil returns formatting TextEdit on unformatted doc.
    let ws_uri = "file:///virtual/unfmt.sn";
    let ws_src = "pub fn unfmt(x:U32)->U32!{}  { x }\n";
    let open_ws = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{ws_uri}","version":1,"text":{}}}}}}}"#,
        json::to_json_string(&Json::s(ws_src))
    );
    let _ = server.handle_message(&open_ws);
    let ws_req = format!(
        r#"{{"jsonrpc":"2.0","id":8,"method":"textDocument/willSaveWaitUntil","params":{{"textDocument":{{"uri":"{ws_uri}"}},"reason":1}}}}"#
    );
    let ws_resp = json::parse_json(&server.handle_message(&ws_req)[0])?;
    let ws_edits = ws_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing willSaveWaitUntil edits")?;
    assert!(
        !ws_edits.is_empty(),
        "expected formatting edit: {ws_resp:?}"
    );

    // 7. Degraded mode returns safe empty arrays / null.
    for _ in 0..4 {
        server.terminate_worker();
        let _ = server.handle_message(&hl_req);
    }
    assert!(server.worker_is_degraded());
    assert_eq!(
        json::parse_json(&server.handle_message(&hl_req)[0])?
            .get("result")
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(0)
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&fold_req)[0])?
            .get("result")
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(0)
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&ws_req)[0])?
            .get("result")
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(0)
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&linked_req)[0])?.get("result"),
        Some(&Json::Null)
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&prep_ok_req)[0])?.get("result"),
        Some(&Json::Null)
    );
    assert_eq!(
        json::parse_json(&server.handle_message(&ren_ok_req)[0])?.get("result"),
        Some(&Json::Null)
    );
    Ok(())
}

#[test]
fn lsp_server_delegates_semantic_tokens_inlay_codelens_moniker_and_type_hierarchy_to_worker()
-> Result<(), String> {
    use sn_lsp::json::{self, Json};
    use sn_lsp::{LspProfile, LspServer};

    let mut server = LspServer::with_worker(
        LspProfile::HostOsSlab,
        None,
        WorkerClientConfig {
            base_backoff_ms: 0,
            max_restarts: 3,
            ..WorkerClientConfig::default()
        },
    );
    let _ = server.handle_message(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{}}"#);

    let uri = "file:///virtual/slice17.sn";
    let src = "// header comment\ninterface Drawable {\n    fn draw(self: Self) -> U32 ! {}\n}\nstruct Widget {\n    id: U32,\n}\nimpl Drawable for Widget {\n    fn draw(self: Widget) -> U32 ! {} { self.id }\n}\n@no_trap\npub fn helper(count: U32) -> U32 ! {Io} { count }\npub fn render(w: Widget) -> U32 ! {Io} { helper(w.id) }\n";
    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","version":1,"text":{}}}}}}}"#,
        json::to_json_string(&Json::s(src))
    );
    let _ = server.handle_message(&open);

    // 1. textDocument/semanticTokens/full
    let sem_full_req = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"textDocument/semanticTokens/full","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#
    );
    let sem_full = json::parse_json(&server.handle_message(&sem_full_req)[0])?;
    let sem_data = sem_full
        .get("result")
        .and_then(|r| r.get("data"))
        .and_then(Json::as_array)
        .ok_or("missing semanticTokens data")?;
    assert!(!sem_data.is_empty() && sem_data.len() % 5 == 0);
    let result_id = sem_full
        .get("result")
        .and_then(|r| r.get("resultId"))
        .and_then(Json::as_str)
        .ok_or("missing resultId")?
        .to_owned();

    // 2. textDocument/semanticTokens/full/delta (unchanged -> empty edits)
    let sem_delta_req = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/semanticTokens/full/delta","params":{{"textDocument":{{"uri":"{uri}"}},"previousResultId":"{result_id}"}}}}"#
    );
    let sem_delta = json::parse_json(&server.handle_message(&sem_delta_req)[0])?;
    let delta_edits = sem_delta
        .get("result")
        .and_then(|r| r.get("edits"))
        .and_then(Json::as_array)
        .ok_or("missing delta edits")?;
    assert_eq!(delta_edits.len(), 0, "expected empty delta: {sem_delta:?}");

    // 3. textDocument/semanticTokens/range
    let sem_range_req = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/semanticTokens/range","params":{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":2,"character":40}}}}}}}}"#
    );
    let sem_range = json::parse_json(&server.handle_message(&sem_range_req)[0])?;
    let range_data = sem_range
        .get("result")
        .and_then(|r| r.get("data"))
        .and_then(Json::as_array)
        .ok_or("missing range data")?;
    assert!(!range_data.is_empty() && range_data.len() % 5 == 0);

    // 4. textDocument/inlayHint
    let hint_req = format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"textDocument/inlayHint","params":{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":20,"character":0}}}}}}}}"#
    );
    let hint_resp = json::parse_json(&server.handle_message(&hint_req)[0])?;
    let hints = hint_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing inlayHint array")?;
    assert!(!hints.is_empty(), "expected inlay hints: {hint_resp:?}");

    // 5. textDocument/codeLens
    let lens_req = format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"textDocument/codeLens","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#
    );
    let lens_resp = json::parse_json(&server.handle_message(&lens_req)[0])?;
    let lenses = lens_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing codeLens array")?;
    assert!(!lenses.is_empty(), "expected code lenses: {lens_resp:?}");

    // 6. textDocument/moniker on `render` (line 12, col 8)
    let mon_req = format!(
        r#"{{"jsonrpc":"2.0","id":6,"method":"textDocument/moniker","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":12,"character":8}}}}}}"#
    );
    let mon_resp = json::parse_json(&server.handle_message(&mon_req)[0])?;
    let mons = mon_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing moniker array")?;
    assert_eq!(mons.len(), 1, "expected 1 moniker: {mon_resp:?}");
    assert_eq!(mons[0].get("kind").and_then(Json::as_str), Some("export"));
    assert_eq!(mons[0].get("scheme").and_then(Json::as_str), Some("shulni"));

    // 7. textDocument/prepareTypeHierarchy + supertypes / subtypes
    let th_widget_req = format!(
        r#"{{"jsonrpc":"2.0","id":7,"method":"textDocument/prepareTypeHierarchy","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":4,"character":8}}}}}}"#
    );
    let th_widget = json::parse_json(&server.handle_message(&th_widget_req)[0])?;
    let widget_items = th_widget
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing Widget typeHierarchy array")?;
    assert_eq!(widget_items.len(), 1);
    let sup_req = format!(
        r#"{{"jsonrpc":"2.0","id":8,"method":"typeHierarchy/supertypes","params":{{"item":{}}}}}"#,
        json::to_json_string(&widget_items[0])
    );
    let sup_resp = json::parse_json(&server.handle_message(&sup_req)[0])?;
    let sups = sup_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing supertypes array")?;
    assert!(
        sups.iter()
            .any(|s| s.get("name").and_then(Json::as_str) == Some("Drawable")),
        "missing Drawable supertype: {sup_resp:?}"
    );

    let th_iface_req = format!(
        r#"{{"jsonrpc":"2.0","id":9,"method":"textDocument/prepareTypeHierarchy","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":1,"character":11}}}}}}"#
    );
    let th_iface = json::parse_json(&server.handle_message(&th_iface_req)[0])?;
    let iface_items = th_iface
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing Drawable typeHierarchy array")?;
    assert_eq!(iface_items.len(), 1);
    let sub_req = format!(
        r#"{{"jsonrpc":"2.0","id":10,"method":"typeHierarchy/subtypes","params":{{"item":{}}}}}"#,
        json::to_json_string(&iface_items[0])
    );
    let sub_resp = json::parse_json(&server.handle_message(&sub_req)[0])?;
    let subs = sub_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing subtypes array")?;
    assert!(
        subs.iter()
            .any(|s| s.get("name").and_then(Json::as_str) == Some("Widget")),
        "missing Widget subtype: {sub_resp:?}"
    );

    // 8. Degraded mode returns safe empty payloads.
    for _ in 0..4 {
        server.terminate_worker();
        let _ = server.handle_message(&sem_full_req);
    }
    assert!(server.worker_is_degraded());
    for req in [&sem_full_req, &sem_delta_req, &sem_range_req] {
        assert_eq!(
            json::parse_json(&server.handle_message(req)[0])?
                .get("result")
                .and_then(|r| r.get("data"))
                .and_then(Json::as_array)
                .map(|a| a.len()),
            Some(0)
        );
    }
    for req in [
        &hint_req,
        &lens_req,
        &mon_req,
        &th_widget_req,
        &sup_req,
        &sub_req,
    ] {
        assert_eq!(
            json::parse_json(&server.handle_message(req)[0])?
                .get("result")
                .and_then(Json::as_array)
                .map(|a| a.len()),
            Some(0)
        );
    }
    Ok(())
}

#[test]
fn lsp_server_delegates_workspace_symbols_on_type_commands_links_will_rename_and_resolves_to_worker()
-> Result<(), String> {
    use sn_lsp::json::{self, Json};
    use sn_lsp::{LspProfile, LspServer};

    let mut server = LspServer::with_worker(
        LspProfile::HostOsSlab,
        None,
        WorkerClientConfig {
            base_backoff_ms: 0,
            max_restarts: 3,
            ..WorkerClientConfig::default()
        },
    );
    let _ = server.handle_message(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{}}"#);

    let helper_uri = "file:///virtual/pkg/helper.sn";
    let helper_src = "pub fn helper_fn(count: U32) -> U32 ! {} { count }\n";
    let main_uri = "file:///virtual/pkg/main.sn";
    let main_src = "use pkg::zebra::z\nuse pkg::helper::helper_fn\npub fn run() -> U32 ! {} {\nlet x: U32 = helper::helper_fn(1);\nx\n}\n";

    let open_helper = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{helper_uri}","version":1,"text":{}}}}}}}"#,
        json::to_json_string(&Json::s(helper_src))
    );
    let open_main = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{main_uri}","version":1,"text":{}}}}}}}"#,
        json::to_json_string(&Json::s(main_src))
    );
    let _ = server.handle_message(&open_helper);
    let _ = server.handle_message(&open_main);

    // 1. workspace/symbol + workspaceSymbol/resolve
    let ws_sym_req =
        r#"{"jsonrpc":"2.0","id":1,"method":"workspace/symbol","params":{"query":"helper"}}"#;
    let ws_sym_resp = json::parse_json(&server.handle_message(ws_sym_req)[0])?;
    let ws_syms = ws_sym_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing workspace/symbol array")?;
    assert!(
        ws_syms
            .iter()
            .any(|s| s.get("name").and_then(Json::as_str) == Some("helper_fn")),
        "missing helper_fn in workspace/symbol: {ws_sym_resp:?}"
    );
    let ws_resolve_req = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"workspaceSymbol/resolve","params":{}}}"#,
        json::to_json_string(&ws_syms[0])
    );
    let ws_resolve = json::parse_json(&server.handle_message(&ws_resolve_req)[0])?;
    assert_eq!(
        ws_resolve
            .get("result")
            .and_then(|r| r.get("location"))
            .and_then(|l| l.get("uri"))
            .and_then(Json::as_str),
        Some(helper_uri)
    );

    // 2. textDocument/onTypeFormatting ("\n" indent and "}" format)
    let on_type_nl_req = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/onTypeFormatting","params":{{"textDocument":{{"uri":"{main_uri}"}},"position":{{"line":3,"character":0}},"ch":"\n"}}}}"#
    );
    let on_type_nl = json::parse_json(&server.handle_message(&on_type_nl_req)[0])?;
    let nl_edits = on_type_nl
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing onTypeFormatting newline edits")?;
    assert_eq!(nl_edits.len(), 1, "expected indent edit: {on_type_nl:?}");
    assert_eq!(
        nl_edits[0].get("newText").and_then(Json::as_str),
        Some("    ")
    );
    let on_type_brace_req = format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"textDocument/onTypeFormatting","params":{{"textDocument":{{"uri":"{main_uri}"}},"position":{{"line":5,"character":1}},"ch":"}}"}}}}"#
    );
    let on_type_brace = json::parse_json(&server.handle_message(&on_type_brace_req)[0])?;
    assert!(
        on_type_brace
            .get("result")
            .and_then(Json::as_array)
            .is_some(),
        "expected array for brace onTypeFormatting: {on_type_brace:?}"
    );

    // 3. workspace/executeCommand (sn-lsp.organizeImports & sn-lsp.formatDocument)
    let org_cmd_req = format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"workspace/executeCommand","params":{{"command":"sn-lsp.organizeImports","arguments":["{main_uri}"]}}}}"#
    );
    let org_cmd = json::parse_json(&server.handle_message(&org_cmd_req)[0])?;
    let org_edits = org_cmd
        .get("result")
        .and_then(|r| r.get("changes"))
        .and_then(|c| c.get(main_uri))
        .and_then(Json::as_array)
        .ok_or("missing organizeImports edits")?;
    assert_eq!(
        org_edits[0].get("newText").and_then(Json::as_str),
        Some("use pkg::helper::helper_fn\nuse pkg::zebra::z")
    );

    let fmt_cmd_req = format!(
        r#"{{"jsonrpc":"2.0","id":6,"method":"workspace/executeCommand","params":{{"command":"sn-lsp.formatDocument","arguments":["{main_uri}"]}}}}"#
    );
    let fmt_cmd = json::parse_json(&server.handle_message(&fmt_cmd_req)[0])?;
    assert!(
        fmt_cmd.get("result").is_some(),
        "missing formatDocument result: {fmt_cmd:?}"
    );

    // 4. codeAction/resolve (source.organizeImports)
    let ca_res_req = format!(
        r#"{{"jsonrpc":"2.0","id":7,"method":"codeAction/resolve","params":{{"title":"Organize imports","kind":"source.organizeImports","data":{{"uri":"{main_uri}","kind":"source.organizeImports"}}}}}}"#
    );
    let ca_res = json::parse_json(&server.handle_message(&ca_res_req)[0])?;
    assert!(
        ca_res
            .get("result")
            .and_then(|r| r.get("edit"))
            .and_then(|e| e.get("changes"))
            .and_then(|c| c.get(main_uri))
            .is_some(),
        "expected resolved organizeImports edit: {ca_res:?}"
    );

    // 5. completionItem/resolve
    let comp_res_req = format!(
        r#"{{"jsonrpc":"2.0","id":8,"method":"completionItem/resolve","params":{{"label":"helper_fn","kind":3,"data":{{"uri":"{helper_uri}"}}}}}}"#
    );
    let comp_res = json::parse_json(&server.handle_message(&comp_res_req)[0])?;
    let comp_doc = comp_res
        .get("result")
        .and_then(|r| r.get("documentation"))
        .and_then(|d| d.get("value"))
        .and_then(Json::as_str)
        .unwrap_or("");
    assert!(
        comp_doc.contains("helper_fn"),
        "expected hover doc in completionItem/resolve: {comp_res:?}"
    );

    // 6. inlayHint/resolve
    let hint_res_req = format!(
        r#"{{"jsonrpc":"2.0","id":9,"method":"inlayHint/resolve","params":{{"position":{{"line":0,"character":7}},"label":"count:","kind":2,"data":{{"uri":"{helper_uri}","name":"helper_fn"}}}}}}"#
    );
    let hint_res = json::parse_json(&server.handle_message(&hint_res_req)[0])?;
    let hint_tip = hint_res
        .get("result")
        .and_then(|r| r.get("tooltip"))
        .and_then(|d| d.get("value"))
        .and_then(Json::as_str)
        .unwrap_or("");
    assert!(
        hint_tip.contains("helper_fn"),
        "expected hover tooltip in inlayHint/resolve: {hint_res:?}"
    );

    // 7. textDocument/documentLink + documentLink/resolve
    let link_req = format!(
        r#"{{"jsonrpc":"2.0","id":10,"method":"textDocument/documentLink","params":{{"textDocument":{{"uri":"{main_uri}"}}}}}}"#
    );
    let link_resp = json::parse_json(&server.handle_message(&link_req)[0])?;
    let links = link_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing documentLink array")?;
    assert_eq!(links.len(), 1, "expected 1 resolved link: {link_resp:?}");
    assert_eq!(
        links[0].get("target").and_then(Json::as_str),
        Some(helper_uri)
    );
    let link_res_req = format!(
        r#"{{"jsonrpc":"2.0","id":11,"method":"documentLink/resolve","params":{}}}"#,
        json::to_json_string(&links[0])
    );
    let link_res = json::parse_json(&server.handle_message(&link_res_req)[0])?;
    let link_tip = link_res
        .get("result")
        .and_then(|r| r.get("tooltip"))
        .and_then(Json::as_str)
        .unwrap_or("");
    assert!(
        link_tip.contains("helper_fn"),
        "expected enriched tooltip in documentLink/resolve: {link_res:?}"
    );

    // 8. codeLens/resolve
    let lens_req = format!(
        r#"{{"jsonrpc":"2.0","id":12,"method":"textDocument/codeLens","params":{{"textDocument":{{"uri":"{helper_uri}"}}}}}}"#
    );
    let lens_resp = json::parse_json(&server.handle_message(&lens_req)[0])?;
    let lenses = lens_resp
        .get("result")
        .and_then(Json::as_array)
        .ok_or("missing codeLens array")?;
    assert!(!lenses.is_empty(), "expected code lens: {lens_resp:?}");
    let lens_res_req = format!(
        r#"{{"jsonrpc":"2.0","id":13,"method":"codeLens/resolve","params":{}}}"#,
        json::to_json_string(&lenses[0])
    );
    let lens_res = json::parse_json(&server.handle_message(&lens_res_req)[0])?;
    assert_eq!(
        lens_res
            .get("result")
            .and_then(|r| r.get("data"))
            .and_then(|d| d.get("name"))
            .and_then(Json::as_str),
        Some("helper_fn")
    );

    // 9. workspace/willRenameFiles
    let rename_files_req = format!(
        r#"{{"jsonrpc":"2.0","id":14,"method":"workspace/willRenameFiles","params":{{"files":[{{"oldUri":"{helper_uri}","newUri":"file:///virtual/pkg/utils.sn"}}]}}}}"#
    );
    let rename_files = json::parse_json(&server.handle_message(&rename_files_req)[0])?;
    let rf_edits = rename_files
        .get("result")
        .and_then(|r| r.get("changes"))
        .and_then(|c| c.get(main_uri))
        .and_then(Json::as_array)
        .ok_or("missing willRenameFiles edits")?;
    assert_eq!(
        rf_edits.len(),
        2,
        "expected use + qualified helper:: edits: {rename_files:?}"
    );
    assert!(
        rf_edits
            .iter()
            .all(|e| e.get("newText").and_then(Json::as_str) == Some("utils"))
    );

    // 10. Degraded mode fails closed for all handlers.
    for _ in 0..4 {
        server.terminate_worker();
        let _ = server.handle_message(ws_sym_req);
    }
    assert!(server.worker_is_degraded());
    for req in [ws_sym_req, on_type_nl_req.as_str(), link_req.as_str()] {
        assert_eq!(
            json::parse_json(&server.handle_message(req)[0])?
                .get("result")
                .and_then(Json::as_array)
                .map(<[_]>::len),
            Some(0)
        );
    }
    for req in [
        org_cmd_req.as_str(),
        fmt_cmd_req.as_str(),
        rename_files_req.as_str(),
    ] {
        assert_eq!(
            json::parse_json(&server.handle_message(req)[0])?.get("result"),
            Some(&Json::Null)
        );
    }
    for req in [
        ca_res_req.as_str(),
        comp_res_req.as_str(),
        hint_res_req.as_str(),
        link_res_req.as_str(),
        lens_res_req.as_str(),
        ws_resolve_req.as_str(),
    ] {
        let resp = json::parse_json(&server.handle_message(req)[0])?;
        assert!(
            resp.get("result").is_some(),
            "expected safe result: {resp:?}"
        );
    }
    Ok(())
}

#[cfg(not(feature = "in-process-oracle"))]
#[test]
fn zero_oracle_sn_lsp_rejects_rust_backend_with_exit_4_oracle_retired() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-lsp");

    let retired = std::process::Command::new(bin)
        .env("SRX_SN_BACKEND", "rust")
        .output()
        .map_err(|e| format!("spawn sn-lsp (rust): {e}"))?;
    assert_eq!(retired.status.code(), Some(4), "expected exit 4");
    let stderr = String::from_utf8_lossy(&retired.stderr);
    assert!(
        stderr.contains("SRX_ERR_ORACLE_RETIRED"),
        "expected SRX_ERR_ORACLE_RETIRED in stderr: {stderr}"
    );

    let bad = std::process::Command::new(bin)
        .env("SRX_SN_BACKEND", "bogus")
        .output()
        .map_err(|e| format!("spawn sn-lsp (bogus): {e}"))?;
    assert_eq!(bad.status.code(), Some(2), "expected exit 2");
    Ok(())
}
