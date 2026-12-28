//! Integration tests for `srx-sn worker --stdio` framed 3-op LSP worker (`ADR-0009`).

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn srx_sn_bin() -> &'static str {
    env!("CARGO_BIN_EXE_srx-sn")
}

struct WorkerProc {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl WorkerProc {
    fn spawn(extra_args: &[&str]) -> Result<Self, String> {
        let mut child = Command::new(srx_sn_bin())
            .args(["worker", "--stdio"])
            .args(extra_args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("failed spawning srx-sn worker: {e}"))?;
        let stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "missing worker stdout".to_owned())?;
        Ok(Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        })
    }

    fn send_cl(&mut self, json: &str) -> Result<String, String> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| "worker stdin closed".to_owned())?;
        write!(stdin, "Content-Length: {}\r\n\r\n{json}", json.len())
            .map_err(|e| format!("write frame failed: {e}"))?;
        stdin.flush().map_err(|e| format!("flush failed: {e}"))?;
        let mut content_len = None;
        loop {
            let mut line = String::new();
            let n = self
                .stdout
                .read_line(&mut line)
                .map_err(|e| format!("read header failed: {e}"))?;
            if n == 0 {
                return Err("unexpected EOF from worker".to_owned());
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
                content_len = rest.trim().parse::<usize>().ok();
            }
        }
        let len = content_len.ok_or_else(|| "missing Content-Length header".to_owned())?;
        let mut buf = vec![0u8; len];
        self.stdout
            .read_exact(&mut buf)
            .map_err(|e| format!("read payload failed: {e}"))?;
        String::from_utf8(buf).map_err(|e| format!("invalid UTF-8 response: {e}"))
    }

    fn finish(mut self) -> Result<(), String> {
        self.stdin.take();
        let status = self
            .child
            .wait()
            .map_err(|e| format!("wait worker failed: {e}"))?;
        if !status.success() {
            return Err(format!("worker exited with {status:?}"));
        }
        Ok(())
    }
}

#[test]
fn worker_stdio_handles_all_three_ops_and_six_lsp_queries() -> Result<(), String> {
    let mut proc = WorkerProc::spawn(&[])?;
    let src = "pub struct Point { x: U64, y: U64 }\n\npub fn helper(p: Point) -> U64 ! {} {\n    p.x + p.y\n}\n\npub fn caller(p: Point) -> U64 ! {} {\n    helper(p)\n}\n";
    let escaped = src.replace('\n', "\\n");
    let path = "virtual/demo.sn";

    let ov = proc.send_cl(&format!(
        "{{\"id\":1,\"op\":\"overlay_update\",\"params\":{{\"path\":\"{path}\",\"version\":1,\"text\":\"{escaped}\"}}}}"
    ))?;
    assert!(
        ov.contains("\"ok\":true") && ov.contains("\"body_hash\":") && ov.contains("@fn:0:helper"),
        "unexpected overlay_update response: {ov}"
    );

    let chk = proc.send_cl(&format!(
        "{{\"id\":2,\"op\":\"check\",\"params\":{{\"manifest_or_root\":\"{path}\"}}}}"
    ))?;
    assert!(
        chk.contains("\"ok\":true")
            && chk.contains("\"fn_count\":2")
            && chk.contains("\"struct_count\":1"),
        "unexpected check response: {chk}"
    );

    let hover = proc.send_cl(&format!(
        "{{\"id\":3,\"op\":\"lsp_query\",\"params\":{{\"kind\":\"hover\",\"path\":\"{path}\",\"line\":2,\"col\":8,\"version\":1}}}}"
    ))?;
    assert!(
        hover.contains("\"ok\":true") && hover.contains("fn helper("),
        "unexpected hover response: {hover}"
    );

    let type_def = proc.send_cl(&format!(
        "{{\"id\":4,\"op\":\"lsp_query\",\"params\":{{\"kind\":\"type_def\",\"path\":\"{path}\",\"line\":2,\"col\":17,\"version\":1}}}}"
    ))?;
    assert!(
        type_def.contains("\"ok\":true") && type_def.contains("\"item_kind\":\"struct\""),
        "unexpected type_def response: {type_def}"
    );

    let impls = proc.send_cl(&format!(
        "{{\"id\":5,\"op\":\"lsp_query\",\"params\":{{\"kind\":\"impl\",\"path\":\"{path}\",\"line\":0,\"col\":12,\"version\":1}}}}"
    ))?;
    assert!(
        impls.contains("\"ok\":true") && impls.contains("\"helper\""),
        "unexpected impl response: {impls}"
    );

    let calls = proc.send_cl(&format!(
        "{{\"id\":6,\"op\":\"lsp_query\",\"params\":{{\"kind\":\"call_hierarchy\",\"path\":\"{path}\",\"line\":2,\"col\":8,\"version\":1}}}}"
    ))?;
    assert!(
        calls.contains("\"ok\":true") && calls.contains("\"caller\""),
        "unexpected call_hierarchy response: {calls}"
    );

    let sel = proc.send_cl(&format!(
        "{{\"id\":7,\"op\":\"lsp_query\",\"params\":{{\"kind\":\"selection_range\",\"path\":\"{path}\",\"line\":2,\"col\":8,\"version\":1}}}}"
    ))?;
    assert!(
        sel.contains("\"ok\":true") && sel.contains("\"ranges\":["),
        "unexpected selection_range response: {sel}"
    );

    let diags = proc.send_cl(&format!(
        "{{\"id\":8,\"op\":\"lsp_query\",\"params\":{{\"kind\":\"diagnostics\",\"path\":\"{path}\",\"line\":0,\"col\":0,\"version\":1}}}}"
    ))?;
    assert!(
        diags.contains("\"ok\":true") && diags.contains("\"count\":0"),
        "unexpected diagnostics response: {diags}"
    );

    proc.finish()
}

#[test]
fn worker_stdio_enforces_lru_eviction_and_version_cancellation() -> Result<(), String> {
    let mut proc = WorkerProc::spawn(&["--max-cache-bytes", "4096"])?;
    let pad = "// ".to_owned() + &"a".repeat(300) + "\n";
    for idx in 0..8 {
        let src = format!("{pad}pub fn f{idx}() -> U64 ! {{}} {{ {idx} }}\n");
        let escaped = src.replace('\n', "\\n");
        let resp = proc.send_cl(&format!(
            "{{\"id\":{},\"op\":\"overlay_update\",\"params\":{{\"path\":\"virtual/f{idx}.sn\",\"version\":2,\"text\":\"{escaped}\"}}}}",
            idx + 1
        ))?;
        assert!(resp.contains("\"ok\":true"), "overlay {idx} failed: {resp}");
        if idx == 7 {
            assert!(
                !resp.contains("\"evictions\":0"),
                "expected LRU eviction under 4096 byte cap: {resp}"
            );
        }
    }

    // Stale overlay_update (version 1 < 2) must be cancelled without clobbering.
    let stale_ov = proc.send_cl(
        "{\"id\":20,\"op\":\"overlay_update\",\"params\":{\"path\":\"virtual/f7.sn\",\"version\":1,\"text\":\"pub fn stale() -> U64 ! {} { 0 }\\n\"}}",
    )?;
    assert!(
        stale_ov.contains("\"superseded\":true") && stale_ov.contains("\"cancelled\":true"),
        "expected superseded stale overlay_update: {stale_ov}"
    );

    // Stale lsp_query (version 1 < 2) must be cancelled.
    let stale_q = proc.send_cl(
        "{\"id\":21,\"op\":\"lsp_query\",\"params\":{\"kind\":\"hover\",\"path\":\"virtual/f7.sn\",\"line\":0,\"col\":0,\"version\":1}}",
    )?;
    assert!(
        stale_q.contains("\"cancelled\":true") && stale_q.contains("stale_version"),
        "expected stale_version cancellation: {stale_q}"
    );

    proc.finish()
}

#[test]
fn worker_stdio_scrubs_k_inv_12_secrets_and_rejects_malformed_frames() -> Result<(), String> {
    let mut proc = WorkerProc::spawn(&[])?;
    let resp = proc.send_cl(
        "{\"id\":1,\"op\":\"overlay_update\",\"params\":{\"path\":\"virtual/SRX-PQC-SK1:canary_worker_secret.sn\",\"version\":1,\"text\":\"pub fn bad() -> U64 ! {} { 0 }\\n\"}}",
    )?;
    assert!(
        !resp.contains("canary_worker_secret") && resp.contains("[REDACTED:K-INV-12]"),
        "K-INV-12 secret canary leaked in worker response: {resp}"
    );
    let resp2 = proc.send_cl(
        "{\"id\":2,\"op\":\"lsp_query\",\"params\":{\"kind\":\"hover\",\"path\":\"virtual/ghp_secret123456.sn\",\"line\":0,\"col\":0}}",
    )?;
    assert!(
        !resp2.contains("ghp_secret123456") && resp2.contains("[REDACTED:K-INV-12]"),
        "K-INV-12 ghp canary leaked in worker response: {resp2}"
    );
    proc.finish()?;

    let mut bad_child = Command::new(srx_sn_bin())
        .args(["worker", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed spawning worker: {e}"))?;
    if let Some(mut stdin) = bad_child.stdin.take() {
        let _ = stdin.write_all(b"Content-Length: 999999999\r\n\r\n{}");
    }
    let out = bad_child
        .wait_with_output()
        .map_err(|e| format!("wait bad worker failed: {e}"))?;
    assert!(
        !out.status.success(),
        "expected malformed Content-Length to fail closed"
    );
    Ok(())
}
