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
