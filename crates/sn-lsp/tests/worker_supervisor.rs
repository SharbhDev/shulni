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
