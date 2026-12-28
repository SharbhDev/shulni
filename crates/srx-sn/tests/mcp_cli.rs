//! Subprocess CLI integration test for `srx-sn mcp` over real `stdin`/`stdout` pipes.

#![forbid(unsafe_code)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn srx_sn_bin() -> &'static str {
    env!("CARGO_BIN_EXE_srx-sn")
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "shulni-mcp-cli-test-{label}-{}-{nanos}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&path).map_err(|e| format!("create temp dir failed: {e}"))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn spawn_mcp() -> Result<(Child, ChildStdin, BufReader<ChildStdout>), String> {
    let mut child = Command::new(srx_sn_bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed spawning srx-sn mcp: {e}"))?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "missing child stdin pipe".to_owned())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "missing child stdout pipe".to_owned())?;
    Ok((child, stdin, BufReader::new(stdout)))
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn send_line(stdin: &mut ChildStdin, line: &str) -> Result<(), String> {
    writeln!(stdin, "{line}").map_err(|e| format!("write stdin failed: {e}"))?;
    stdin
        .flush()
        .map_err(|e| format!("flush stdin failed: {e}"))
}

fn read_line(stdout: &mut BufReader<ChildStdout>) -> Result<String, String> {
    let mut buf = String::new();
    let n = stdout
        .read_line(&mut buf)
        .map_err(|e| format!("read stdout failed: {e}"))?;
    if n == 0 {
        return Err("unexpected EOF from srx-sn mcp stdout".to_owned());
    }
    Ok(buf)
}

fn read_content_length_frame(stdout: &mut BufReader<ChildStdout>) -> Result<String, String> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = stdout
            .read_line(&mut line)
            .map_err(|e| format!("read header failed: {e}"))?;
        if n == 0 {
            return Err("unexpected EOF while reading MCP headers".to_owned());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some(val) = trimmed.strip_prefix("Content-Length:") {
            let len = val
                .trim()
                .parse::<usize>()
                .map_err(|e| format!("bad Content-Length '{val}': {e}"))?;
            content_length = Some(len);
        }
    }
    let len = content_length.ok_or_else(|| "missing Content-Length header".to_owned())?;
    let mut body = vec![0u8; len];
    stdout
        .read_exact(&mut body)
        .map_err(|e| format!("read frame body failed: {e}"))?;
    String::from_utf8(body).map_err(|e| format!("invalid UTF-8 MCP frame: {e}"))
}

fn wait_clean_exit(child: Child, stdin: ChildStdin) -> Result<(), String> {
    drop(stdin);
    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait_with_output failed: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "srx-sn mcp exited with {:?}, stderr: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

#[test]
fn mcp_cli_newline_framed_end_to_end() -> Result<(), String> {
    let dir = TempDirGuard::new("newline")?;
    let cache_dir = dir.path().join("cache");
    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    let demo_path = dir.path().join("demo.sn");
    let demo_src = "pub fn add(x: U32) -> U32 ! {} { let mut y: U32 = x + 1; y }\n";
    fs::write(&demo_path, demo_src).map_err(|e| e.to_string())?;

    let secret_hex = "00112233445566778899aabbccddeeff";
    let secret_path = dir.path().join("secret.sn");
    let secret_src = format!("pub fn bad() -> U32 ! {{}} {{ SRX-PQC-SK1:{secret_hex} }}\n");
    fs::write(&secret_path, &secret_src).map_err(|e| e.to_string())?;

    let missing_token = "deadbeefcafebabe";
    let missing_secret_path = dir
        .path()
        .join(format!("missing-SRX-PQC-SK1:{missing_token}.sn"));

    let sharbh_core = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../stdlib/sharbh-core");
    let demo_esc = json_escape(&demo_path.display().to_string());
    let cache_esc = json_escape(&cache_dir.display().to_string());
    let secret_esc = json_escape(&secret_path.display().to_string());
    let missing_esc = json_escape(&missing_secret_path.display().to_string());
    let sharbh_esc = json_escape(&sharbh_core.display().to_string());

    let (child, mut stdin, mut stdout) = spawn_mcp()?;

    send_line(
        &mut stdin,
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\"}}",
    )?;
    let r1 = read_line(&mut stdout)?;
    assert!(
        r1.contains("\"protocolVersion\":\"2024-11-05\""),
        "r1: {r1}"
    );
    assert!(r1.contains("\"name\":\"srx-sn\""), "r1: {r1}");

    send_line(
        &mut stdin,
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}",
    )?;

    send_line(
        &mut stdin,
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}",
    )?;
    let r2 = read_line(&mut stdout)?;
    assert!(r2.contains("\"id\":2"), "r2: {r2}");
    for tool in [
        "shulni_stdlib_index",
        "shulni_repo_map",
        "shulni_cas_index",
        "shulni_cas_patch",
        "shulni_check",
        "shulni_fix",
        "shulni_frontier_encode",
        "shulni_frontier_decode",
        "search",
        "execute",
    ] {
        assert!(r2.contains(tool), "missing tool {tool} in r2: {r2}");
    }

    send_line(
        &mut stdin,
        "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"shulni_stdlib_index\",\"arguments\":{}}}",
    )?;
    let r3 = read_line(&mut stdout)?;
    assert!(r3.contains("\"isError\":false"), "r3: {r3}");
    assert!(r3.contains("schema_version: 1"), "r3: {r3}");

    send_line(
        &mut stdin,
        &format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_repo_map\",\"arguments\":{{\"path\":\"{sharbh_esc}\",\"max_tokens\":500}}}}}}"
        ),
    )?;
    let r4 = read_line(&mut stdout)?;
    assert!(r4.contains("\"isError\":false"), "r4: {r4}");
    assert!(r4.contains("agent_new"), "r4: {r4}");

    send_line(
        &mut stdin,
        &format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":\"{demo_esc}\"}}}}}}"
        ),
    )?;
    let r5_prev = read_line(&mut stdout)?;
    assert!(r5_prev.contains("\"isError\":false"), "r5_prev: {r5_prev}");
    assert!(
        r5_prev.contains("\\\"status\\\":\\\"preview\\\""),
        "r5_prev: {r5_prev}"
    );
    assert!(
        r5_prev.contains("\\\"committed\\\":false"),
        "r5_prev: {r5_prev}"
    );
    assert!(r5_prev.contains("\\\"applied\\\":1"), "r5_prev: {r5_prev}");
    assert!(
        r5_prev.contains("\\\"changed\\\":true"),
        "r5_prev: {r5_prev}"
    );
    let marker = "\\\"reviewed_digest\\\":\\\"";
    let d_start = r5_prev
        .find(marker)
        .ok_or_else(|| format!("missing reviewed_digest in {r5_prev}"))?
        + marker.len();
    let d_end = r5_prev[d_start..]
        .find("\\\"")
        .ok_or_else(|| format!("unterminated reviewed_digest in {r5_prev}"))?;
    let fix_digest = r5_prev[d_start..d_start + d_end].to_owned();
    let before_commit = fs::read_to_string(&demo_path).map_err(|e| e.to_string())?;
    assert!(
        before_commit.contains("let mut"),
        "preview must not modify disk: {before_commit}"
    );

    send_line(
        &mut stdin,
        &format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":50,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":\"{demo_esc}\",\"commit\":true,\"reviewed_digest\":\"bad-digest\"}}}}}}"
        ),
    )?;
    let r5_bad = read_line(&mut stdout)?;
    assert!(r5_bad.contains("\"isError\":true"), "r5_bad: {r5_bad}");
    assert_eq!(
        fs::read_to_string(&demo_path).map_err(|e| e.to_string())?,
        before_commit
    );

    send_line(
        &mut stdin,
        &format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":51,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":\"{demo_esc}\",\"commit\":true,\"reviewed_digest\":\"{fix_digest}\"}}}}}}"
        ),
    )?;
    let r5 = read_line(&mut stdout)?;
    assert!(r5.contains("\"isError\":false"), "r5: {r5}");
    assert!(r5.contains("\\\"committed\\\":true"), "r5: {r5}");
    assert!(r5.contains("\\\"applied\\\":1"), "r5: {r5}");
    assert!(r5.contains("\\\"changed\\\":true"), "r5: {r5}");
    let fixed_src = fs::read_to_string(&demo_path).map_err(|e| e.to_string())?;
    assert!(
        fixed_src.contains("let y: U32 = x + 1;"),
        "fixed_src: {fixed_src}"
    );
    assert!(!fixed_src.contains("let mut"), "fixed_src: {fixed_src}");

    send_line(
        &mut stdin,
        &format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_check\",\"arguments\":{{\"file\":\"{demo_esc}\"}}}}}}"
        ),
    )?;
    let r6 = read_line(&mut stdout)?;
    assert!(r6.contains("\"isError\":false"), "r6: {r6}");
    assert!(r6.contains("\\\"status\\\":\\\"ok\\\""), "r6: {r6}");

    send_line(
        &mut stdin,
        &format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_cas_index\",\"arguments\":{{\"file\":\"{demo_esc}\",\"cache_dir\":\"{cache_esc}\",\"epoch\":1}}}}}}"
        ),
    )?;
    let r7 = read_line(&mut stdout)?;
    assert!(r7.contains("\"isError\":false"), "r7: {r7}");
    assert!(r7.contains("@fn:0"), "r7: {r7}");

    send_line(
        &mut stdin,
        &format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_cas_patch\",\"arguments\":{{\"file\":\"{demo_esc}\",\"cache_dir\":\"{cache_esc}\",\"epoch\":1,\"handle\":\"@fn:0\",\"lock_contracts\":true,\"new_content\":\"pub fn add(x: U32) -> U32 ! {{Io}} {{ let y: U32 = x + 1; y }}\"}}}}}}"
        ),
    )?;
    let r8 = read_line(&mut stdout)?;
    assert!(r8.contains("\"isError\":true"), "r8: {r8}");
    assert!(r8.contains("Human approval required"), "r8: {r8}");
    assert!(
        r8.contains("capability_change") || r8.contains("Effect capability changed"),
        "r8: {r8}"
    );
    let after_denied_patch = fs::read_to_string(&demo_path).map_err(|e| e.to_string())?;
    assert_eq!(after_denied_patch, fixed_src);

    send_line(
        &mut stdin,
        &format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_check\",\"arguments\":{{\"file\":\"{secret_esc}\"}}}}}}"
        ),
    )?;
    let r9 = read_line(&mut stdout)?;
    assert!(r9.contains("\"isError\":true"), "r9: {r9}");
    assert!(!r9.contains(secret_hex), "secret token leaked in r9: {r9}");

    send_line(
        &mut stdin,
        &format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_check\",\"arguments\":{{\"file\":\"{missing_esc}\"}}}}}}"
        ),
    )?;
    let r10 = read_line(&mut stdout)?;
    assert!(r10.contains("\"isError\":true"), "r10: {r10}");
    assert!(
        !r10.contains(missing_token),
        "secret token leaked in r10: {r10}"
    );
    assert!(r10.contains("[REDACTED:K-INV-12]"), "r10: {r10}");

    wait_clean_exit(child, stdin)
}

#[test]
fn mcp_cli_content_length_framing_roundtrip() -> Result<(), String> {
    let (child, mut stdin, mut stdout) = spawn_mcp()?;
    let payload = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\"}}";
    let frame = format!("Content-Length: {}\r\n\r\n{payload}", payload.len());
    stdin
        .write_all(frame.as_bytes())
        .map_err(|e| format!("write frame failed: {e}"))?;
    stdin.flush().map_err(|e| format!("flush failed: {e}"))?;

    let resp = read_content_length_frame(&mut stdout)?;
    assert!(
        resp.contains("\"protocolVersion\":\"2024-11-05\""),
        "resp: {resp}"
    );
    assert!(resp.contains("\"name\":\"srx-sn\""), "resp: {resp}");

    wait_clean_exit(child, stdin)
}
