//! Crash-resilient supervisor client for the 3-op `srx-sn worker --stdio` subprocess.
//!
//! Reuses [`crate::transport`] (`Content-Length` framing, `8 MiB` frame cap, `8 KiB`
//! header cap, `64` headers) and [`crate::json`] with a `5 s` per-request timeout,
//! exponential backoff, max-`3` restarts with overlay replay, and read-only degraded
//! diagnostics when the worker exhausts its restart budget (`ADR-0009`).

use crate::json::{self, Json};
use crate::transport::{read_message, write_message};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

/// Default maximum restarts before entering read-only degraded mode.
pub const MAX_WORKER_RESTARTS: u32 = 3;

/// Default per-request timeout (`5 s`).
pub const DEFAULT_WORKER_TIMEOUT_MS: u64 = 5_000;

/// Default `G15` worker LRU cache limit (`50 MiB`).
pub const DEFAULT_WORKER_CACHE_BYTES: usize = 50 * 1024 * 1024;

/// Maximum number of overlays retained in the supervisor replay map.
pub const MAX_SUPERVISOR_OVERLAYS: usize = 4096;

/// Maximum UTF-8 source buffer accepted per overlay (`16 MiB`).
pub const MAX_SUPERVISOR_SOURCE_BYTES: usize = 16 * 1024 * 1024;

const MAX_WORKER_PATH_BYTES: usize = 4_096;

/// Configuration for [`WorkerSupervisor`].
#[derive(Clone, Debug)]
pub struct WorkerClientConfig {
    pub bin: Option<PathBuf>,
    pub extra_args: Vec<String>,
    pub profile: String,
    pub depot_dir: Option<PathBuf>,
    pub max_cache_bytes: usize,
    pub timeout_ms: u64,
    pub max_restarts: u32,
    pub base_backoff_ms: u64,
}

impl Default for WorkerClientConfig {
    fn default() -> Self {
        Self {
            bin: None,
            extra_args: Vec::new(),
            profile: "host".to_owned(),
            depot_dir: None,
            max_cache_bytes: DEFAULT_WORKER_CACHE_BYTES,
            timeout_ms: DEFAULT_WORKER_TIMEOUT_MS,
            max_restarts: MAX_WORKER_RESTARTS,
            base_backoff_ms: 25,
        }
    }
}

struct ActiveWorker {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Result<Option<String>, String>>,
}

impl ActiveWorker {
    fn terminate(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Supervises one `srx-sn worker --stdio` subprocess with overlay replay and circuit breaker.
pub struct WorkerSupervisor {
    config: WorkerClientConfig,
    child: Option<ActiveWorker>,
    overlays: BTreeMap<String, (u64, String)>,
    next_id: u64,
    restart_count: u32,
    has_spawned: bool,
    degraded: bool,
    warned_rust_backend: bool,
}

impl std::fmt::Debug for WorkerSupervisor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerSupervisor")
            .field("config", &self.config)
            .field("overlay_count", &self.overlays.len())
            .field("running", &self.child.is_some())
            .field("restart_count", &self.restart_count)
            .field("degraded", &self.degraded)
            .finish()
    }
}

impl Drop for WorkerSupervisor {
    fn drop(&mut self) {
        self.terminate_child();
    }
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
}

fn is_shulni_workspace_root(dir: &Path) -> bool {
    is_regular_file(&dir.join("Cargo.toml"))
        && (is_regular_file(&dir.join("crates/srx-sn/Cargo.toml"))
            || is_regular_file(&dir.join("compiler/srx-sn/sn.toml")))
}

fn sanitize_path_display(path: &Path) -> String {
    let scrubbed = crate::scrub::scrub_and_strip_terminal_escapes(&path.display().to_string());
    if scrubbed.len() <= 256 {
        return scrubbed;
    }
    let mut end = 256usize;
    while end > 0 && !scrubbed.is_char_boundary(end) {
        end -= 1;
    }
    scrubbed[..end].to_owned()
}

fn check_workspace_worker_candidate(
    candidate: &Path,
    label: &str,
) -> Result<Option<PathBuf>, String> {
    crate::manifest_local::check_safe_ancestors_nofollow(candidate)?;
    if fs::symlink_metadata(candidate).is_ok() {
        if !is_regular_file(candidate) {
            return Err(format!(
                "{label} worker binary '{}' must be a regular non-symlink file.",
                sanitize_path_display(candidate)
            ));
        }
        return Ok(Some(candidate.to_path_buf()));
    }
    Ok(None)
}

fn find_workspace_worker_bin(root: &Path, exe_name: &str) -> Result<Option<PathBuf>, String> {
    for (rel, label) in [
        ("target/bootstrap", "Bootstrap"),
        ("target/release", "Release"),
        ("target/debug", "Debug"),
    ] {
        let candidate = root.join(rel).join(exe_name);
        if let Some(found) = check_workspace_worker_candidate(&candidate, label)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn find_workspace_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd);
    }
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.to_path_buf());
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    for start in candidates {
        for anc in start.ancestors() {
            if is_shulni_workspace_root(anc) {
                return Some(anc.to_path_buf());
            }
        }
    }
    None
}

fn has_control_or_invisible(s: &str) -> bool {
    s.chars()
        .any(|c| c.is_control() || crate::scrub::is_disallowed_invisible(c))
}

fn is_windows_reserved_device_name(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or(seg).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn has_unsafe_path_segment(path: &Path) -> bool {
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            let Some(seg) = os.to_str() else {
                return true;
            };
            if seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with(' ')
                    || (sub.ends_with('.') && sub != "." && sub != "..")
                    || is_windows_reserved_device_name(sub)
            }) {
                return true;
            }
        }
    }
    false
}

fn validate_overlay_path(path: &str) -> Result<(), String> {
    if path.trim().is_empty()
        || path.len() > MAX_WORKER_PATH_BYTES
        || has_control_or_invisible(path)
    {
        return Err(
            "Overlay path is empty, oversized, or contains control/invisible characters."
                .to_owned(),
        );
    }
    Ok(())
}

fn validate_env_bin(val: &std::ffi::OsStr) -> Result<PathBuf, String> {
    if val.is_empty() {
        return Err("SRX_SN_BIN must not be empty.".to_owned());
    }
    let Some(s) = val.to_str() else {
        return Err("SRX_SN_BIN must be valid UTF-8.".to_owned());
    };
    if s.len() > MAX_WORKER_PATH_BYTES
        || s.trim().is_empty()
        || s != s.trim()
        || s.starts_with('-')
        || has_control_or_invisible(s)
    {
        return Err(
            "SRX_SN_BIN exceeds max length or contains whitespace-only, untrimmed, flag-like, control, or invisible chars."
                .to_owned(),
        );
    }
    let path = PathBuf::from(s);
    if has_unsafe_path_segment(&path) {
        return Err(format!(
            "SRX_SN_BIN path '{}' contains an unsafe Windows device name, ADS colon, or trailing dot/space.",
            sanitize_path_display(&path)
        ));
    }
    crate::manifest_local::check_safe_ancestors_nofollow(&path)?;
    if !is_regular_file(&path) {
        return Err(format!(
            "SRX_SN_BIN path '{}' is not an existing regular file.",
            sanitize_path_display(&path)
        ));
    }
    Ok(path)
}

fn resolve_worker_bin(config: &WorkerClientConfig) -> Result<PathBuf, String> {
    if let Some(ref b) = config.bin {
        let Some(s) = b.to_str() else {
            return Err("Worker binary path must be valid UTF-8.".to_owned());
        };
        if s.is_empty()
            || s.len() > MAX_WORKER_PATH_BYTES
            || s.trim().is_empty()
            || s != s.trim()
            || s.starts_with('-')
            || has_control_or_invisible(s)
        {
            return Err(
                "Worker binary path is empty, oversized, or contains invalid characters."
                    .to_owned(),
            );
        }
        if has_unsafe_path_segment(b) {
            return Err(format!(
                "Worker binary path '{}' contains an unsafe Windows device name, ADS colon, or trailing dot/space.",
                sanitize_path_display(b)
            ));
        }
        crate::manifest_local::check_safe_ancestors_nofollow(b)?;
        if !is_regular_file(b) {
            return Err(format!(
                "Worker binary path '{}' is not an existing regular file.",
                sanitize_path_display(b)
            ));
        }
        return Ok(b.clone());
    }
    if let Some(val) = env::var_os("SRX_SN_BIN") {
        return validate_env_bin(&val);
    }
    let exe_name = format!("srx-sn{}", env::consts::EXE_SUFFIX);
    if let Ok(cur) = env::current_exe() {
        if let Some(sibling) = cur.parent().map(|p| p.join(&exe_name))
            && crate::manifest_local::check_safe_ancestors_nofollow(&sibling).is_ok()
            && is_regular_file(&sibling)
        {
            return Ok(sibling);
        }
        if let Some(parent_sib) = cur
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join(&exe_name))
            && crate::manifest_local::check_safe_ancestors_nofollow(&parent_sib).is_ok()
            && is_regular_file(&parent_sib)
        {
            return Ok(parent_sib);
        }
    }
    if let Some(root) = find_workspace_root()
        && let Some(found) = find_workspace_worker_bin(&root, &exe_name)?
    {
        return Ok(found);
    }
    Ok(PathBuf::from("srx-sn"))
}

fn degraded_envelope(id: u64, max_restarts: u32) -> Json {
    Json::obj([
        ("id", Json::Number(id.min(i64::MAX as u64) as i64)),
        ("ok", Json::Bool(false)),
        (
            "payload",
            Json::obj([
                ("degraded", Json::Bool(true)),
                ("read_only", Json::Bool(true)),
            ]),
        ),
        (
            "diagnostics",
            Json::Array(vec![Json::obj([
                ("code", Json::s("LSP_WORKER_DEGRADED")),
                ("severity", Json::s("warning")),
                ("line", Json::Number(1)),
                ("col", Json::Number(1)),
                (
                    "message",
                    Json::s(format!(
                        "srx-sn worker degraded after {max_restarts} restarts; read-only diagnostics mode active."
                    )),
                ),
            ])]),
        ),
        ("body_hash", Json::s("")),
        ("fn_handles", Json::Array(Vec::new())),
    ])
}

fn validate_response_envelope(resp: &Json, expected_id: u64) -> Result<(), String> {
    if !matches!(resp, Json::Object(_)) {
        return Err("Worker response must be a JSON object.".to_owned());
    }
    let exp = expected_id.min(i64::MAX as u64) as i64;
    if resp.get("id").and_then(Json::as_i64) != Some(exp) {
        return Err(format!("Worker response id mismatch (expected {exp})."));
    }
    if resp.get("ok").and_then(Json::as_bool).is_none() {
        return Err("Worker response missing boolean 'ok'.".to_owned());
    }
    Ok(())
}

impl WorkerSupervisor {
    /// Creates a new supervisor without eagerly spawning the child process.
    #[must_use]
    pub fn new(config: WorkerClientConfig) -> Self {
        Self {
            config,
            child: None,
            overlays: BTreeMap::new(),
            next_id: 1,
            restart_count: 0,
            has_spawned: false,
            degraded: false,
            warned_rust_backend: false,
        }
    }

    /// Returns `true` once the supervisor has exhausted its restart budget.
    #[must_use]
    pub fn is_degraded(&self) -> bool {
        self.degraded
    }

    /// Returns the number of worker restarts performed so far.
    #[must_use]
    pub fn restart_count(&self) -> u32 {
        self.restart_count
    }

    /// Forcefully kills and reaps the currently running worker subprocess, if any.
    pub fn terminate_child(&mut self) {
        if let Some(mut active) = self.child.take() {
            active.terminate();
        }
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn warn_rust_backend_once(&mut self) {
        if !self.warned_rust_backend && env::var("SRX_SN_BACKEND").ok().as_deref() == Some("rust") {
            self.warned_rust_backend = true;
            let _ = writeln!(
                std::io::stderr(),
                "warning: SRX_SN_BACKEND=rust is deprecated during ADR-0009 soak."
            );
        }
    }

    fn spawn_child(&mut self) -> Result<(), String> {
        self.warn_rust_backend_once();
        let bin = resolve_worker_bin(&self.config)?;
        let mut cmd = Command::new(&bin);
        if self.config.extra_args.is_empty() {
            if self.config.profile.trim().is_empty()
                || self.config.profile.starts_with('-')
                || self.config.profile.chars().any(char::is_whitespace)
                || self.config.profile.len() > MAX_WORKER_PATH_BYTES
                || has_control_or_invisible(&self.config.profile)
            {
                return Err(
                    "Worker profile is empty, oversized, or contains invalid characters."
                        .to_owned(),
                );
            }
            cmd.args([
                "worker",
                "--stdio",
                "--profile",
                &self.config.profile,
                "--max-cache-bytes",
                &self.config.max_cache_bytes.to_string(),
                "--timeout-ms",
                &self.config.timeout_ms.to_string(),
            ]);
            if let Some(ref depot) = self.config.depot_dir {
                let s = depot
                    .to_str()
                    .ok_or_else(|| "Worker depot path must be valid UTF-8.".to_owned())?;
                if s.trim().is_empty()
                    || s.len() > MAX_WORKER_PATH_BYTES
                    || has_control_or_invisible(s)
                {
                    return Err("Worker depot path is empty, oversized, or invalid.".to_owned());
                }
                crate::manifest_local::check_safe_ancestors_nofollow(depot)?;
                match fs::symlink_metadata(depot) {
                    Ok(meta)
                        if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() =>
                    {
                        return Err(format!(
                            "Worker depot path '{}' must be a regular non-symlink directory.",
                            sanitize_path_display(depot)
                        ));
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        return Err(format!(
                            "Failed inspecting worker depot '{}': {e}",
                            sanitize_path_display(depot)
                        ));
                    }
                }
                let depot_arg = if depot.is_relative() && s.starts_with('-') {
                    Path::new(".").join(depot).into_os_string()
                } else {
                    depot.as_os_str().to_os_string()
                };
                cmd.arg("--depot").arg(depot_arg);
            }
        } else {
            cmd.args(&self.config.extra_args);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().map_err(|e| {
            format!(
                "Failed spawning worker '{}': {e}",
                sanitize_path_display(&bin)
            )
        })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Failed capturing worker stdin.".to_owned())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed capturing worker stdout.".to_owned())?;
        let (tx, rx) = mpsc::channel();
        if let Err(e) = thread::Builder::new()
            .name("sn-lsp-worker-reader".to_owned())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let msg = read_message(&mut reader);
                    let done = matches!(msg, Ok(None) | Err(_));
                    if tx.send(msg).is_err() || done {
                        break;
                    }
                }
            })
        {
            drop(stdin);
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("Failed spawning worker reader thread: {e}"));
        }
        self.child = Some(ActiveWorker {
            child,
            stdin: Some(stdin),
            rx,
        });
        self.has_spawned = true;
        Ok(())
    }

    fn send_once(&mut self, id: u64, op: &str, params: &Json) -> Result<Json, String> {
        let req = Json::obj([
            ("id", Json::Number(id.min(i64::MAX as u64) as i64)),
            ("op", Json::s(op)),
            ("params", params.clone()),
        ]);
        let encoded = json::to_json_string(&req);
        let timeout = Duration::from_millis(self.config.timeout_ms);
        let active = self
            .child
            .as_mut()
            .ok_or_else(|| "Worker process is not running.".to_owned())?;
        let stdin = active
            .stdin
            .as_mut()
            .ok_or_else(|| "Worker stdin closed.".to_owned())?;
        write_message(stdin, &encoded)?;
        match active.rx.recv_timeout(timeout) {
            Ok(Ok(Some(raw))) => {
                let resp = json::parse_json(&raw)?;
                validate_response_envelope(&resp, id)?;
                Ok(resp)
            }
            Ok(Ok(None)) => Err("Worker closed stdout (EOF).".to_owned()),
            Ok(Err(e)) => Err(format!("Worker read failed: {e}")),
            Err(RecvTimeoutError::Timeout) => Err(format!(
                "Worker request timed out after {} ms.",
                self.config.timeout_ms
            )),
            Err(RecvTimeoutError::Disconnected) => Err("Worker reader thread exited.".to_owned()),
        }
    }

    fn replay_overlays(&mut self, skip_path: Option<&str>) -> Result<(), String> {
        let snapshot: Vec<(String, u64, String)> = self
            .overlays
            .iter()
            .filter(|(k, _)| Some(k.as_str()) != skip_path)
            .map(|(k, (v, t))| (k.clone(), *v, t.clone()))
            .collect();
        for (path, version, text) in snapshot {
            let id = self.alloc_id();
            let params = Json::obj([
                ("path", Json::s(path)),
                ("version", Json::Number(version.min(i64::MAX as u64) as i64)),
                ("text", Json::s(text)),
            ]);
            let _ = self.send_once(id, "overlay_update", &params)?;
        }
        Ok(())
    }

    fn send_with_recovery(
        &mut self,
        op: &str,
        params: Json,
        skip_replay_path: Option<&str>,
    ) -> Result<Json, String> {
        let id = self.alloc_id();
        if self.degraded {
            return Ok(degraded_envelope(id, self.config.max_restarts));
        }

        loop {
            if self.child.is_none() {
                if self.has_spawned && !self.try_restart_budget() {
                    return Ok(degraded_envelope(id, self.config.max_restarts));
                }
                if let Err(_spawn_err) = self.spawn_child() {
                    if !self.try_restart_budget() {
                        return Ok(degraded_envelope(id, self.config.max_restarts));
                    }
                    continue;
                }
                if self.restart_count > 0
                    && let Err(_replay_err) = self.replay_overlays(skip_replay_path)
                {
                    self.terminate_child();
                    continue;
                }
            }

            match self.send_once(id, op, &params) {
                Ok(resp) => return Ok(resp),
                Err(_io_err) => {
                    self.terminate_child();
                }
            }
        }
    }

    fn try_restart_budget(&mut self) -> bool {
        if self.restart_count >= self.config.max_restarts {
            self.degraded = true;
            return false;
        }
        self.restart_count = self.restart_count.saturating_add(1);
        if self.config.base_backoff_ms > 0 {
            let shift = (self.restart_count.saturating_sub(1)).min(6);
            let delay_ms = self.config.base_backoff_ms.saturating_mul(1u64 << shift);
            thread::sleep(Duration::from_millis(delay_ms));
        }
        true
    }

    /// Sends an `overlay_update` operation and records it for crash replay.
    pub fn overlay_update(&mut self, path: &str, version: u64, text: &str) -> Result<Json, String> {
        validate_overlay_path(path)?;
        if text.len() > MAX_SUPERVISOR_SOURCE_BYTES {
            return Err("Overlay source exceeds 16 MiB cap.".to_owned());
        }
        if !self.overlays.contains_key(path) && self.overlays.len() >= MAX_SUPERVISOR_OVERLAYS {
            return Err("Supervisor overlay limit exceeded.".to_owned());
        }
        let should_store = self
            .overlays
            .get(path)
            .is_none_or(|(existing_ver, _)| version >= *existing_ver);
        if should_store {
            self.overlays
                .insert(path.to_owned(), (version, text.to_owned()));
        }
        let params = Json::obj([
            ("path", Json::s(path)),
            ("version", Json::Number(version.min(i64::MAX as u64) as i64)),
            ("text", Json::s(text)),
        ]);
        self.send_with_recovery("overlay_update", params, Some(path))
    }

    fn apply_local_remove(&mut self, path: &str, version: u64) {
        let should_remove = self
            .overlays
            .get(path)
            .is_none_or(|(existing_ver, _)| version >= *existing_ver);
        if should_remove {
            let _ = self.overlays.remove(path);
        }
    }

    /// Removes a tracked overlay from both the supervisor and the worker.
    pub fn remove_overlay(&mut self, path: &str, version: u64) -> Result<Json, String> {
        validate_overlay_path(path)?;
        self.apply_local_remove(path, version);
        let params = Json::obj([
            ("path", Json::s(path)),
            ("version", Json::Number(version.min(i64::MAX as u64) as i64)),
            ("remove", Json::Bool(true)),
        ]);
        self.send_with_recovery("overlay_update", params, Some(path))
    }

    /// Sends a `check` operation for a package manifest, root directory, or `.sn` file.
    pub fn check(&mut self, manifest_or_root: &str) -> Result<Json, String> {
        let params = Json::obj([("manifest_or_root", Json::s(manifest_or_root))]);
        self.send_with_recovery("check", params, None)
    }

    /// Sends an `lsp_query` operation (`hover`, `type_def`, `impl`, `call_hierarchy`,
    /// `selection_range`, or `diagnostics`).
    pub fn lsp_query(
        &mut self,
        kind: &str,
        path: &str,
        line: u32,
        col: u32,
        version: Option<u64>,
    ) -> Result<Json, String> {
        let mut entries = vec![
            ("kind", Json::s(kind)),
            ("path", Json::s(path)),
            ("line", Json::Number(i64::from(line))),
            ("col", Json::Number(i64::from(col))),
        ];
        if let Some(v) = version {
            entries.push(("version", Json::Number(v.min(i64::MAX as u64) as i64)));
        }
        self.send_with_recovery("lsp_query", Json::obj(entries), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_update_and_remove_reject_invalid_paths_and_spawn_scrubs_depot_errors()
    -> Result<(), String> {
        use std::time::{SystemTime, UNIX_EPOCH};

        let mut sup = WorkerSupervisor::new(WorkerClientConfig::default());
        let oversized = "a".repeat(MAX_WORKER_PATH_BYTES + 1);
        for bad in [
            "",
            "   ",
            "bad\0path.sn",
            "bad\npath.sn",
            "bad\u{202E}path.sn",
            "bad\u{3164}path.sn",
            oversized.as_str(),
        ] {
            assert!(
                sup.overlay_update(bad, 1, "fn main() {}").is_err(),
                "expected overlay_update rejection for {bad:?}"
            );
            assert!(
                sup.remove_overlay(bad, 1).is_err(),
                "expected remove_overlay rejection for {bad:?}"
            );
        }
        assert!(sup.overlays.is_empty());

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            env::temp_dir().join(format!("sn-lsp-depot-scrub-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let fake_bin = dir.join("fake_srx_sn");
        fs::write(&fake_bin, b"stub").map_err(|e| e.to_string())?;
        let canary_file = dir.join("ghp_worker_depot_canary12345");
        fs::write(&canary_file, b"not a dir").map_err(|e| e.to_string())?;

        let mut sup = WorkerSupervisor::new(WorkerClientConfig {
            bin: Some(fake_bin),
            depot_dir: Some(canary_file),
            ..WorkerClientConfig::default()
        });
        let err = sup.spawn_child().err().unwrap_or_default();
        assert!(err.contains("[REDACTED:K-INV-12]"), "unexpected: {err}");
        assert!(
            !err.contains("worker_depot_canary12345"),
            "leaked secret: {err}"
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn stale_remove_overlay_preserves_newer_overlay() {
        let mut sup = WorkerSupervisor::new(WorkerClientConfig::default());
        sup.overlays
            .insert("virtual/a.sn".to_owned(), (3, "pub fn v3() {}".to_owned()));
        sup.apply_local_remove("virtual/a.sn", 2);
        assert!(sup.overlays.contains_key("virtual/a.sn"));
        sup.apply_local_remove("virtual/a.sn", 3);
        assert!(!sup.overlays.contains_key("virtual/a.sn"));
    }

    #[test]
    fn validate_response_envelope_checks_object_id_and_ok() {
        let ok_resp = Json::obj([("id", Json::Number(7)), ("ok", Json::Bool(true))]);
        assert!(validate_response_envelope(&ok_resp, 7).is_ok());
        assert!(validate_response_envelope(&ok_resp, 8).is_err());
        assert!(validate_response_envelope(&Json::Null, 7).is_err());
        let missing_ok = Json::obj([("id", Json::Number(7))]);
        assert!(validate_response_envelope(&missing_ok, 7).is_err());
    }

    #[test]
    fn validate_env_bin_rejects_invalid_and_missing_paths() {
        use std::ffi::OsStr;
        assert!(validate_env_bin(OsStr::new("")).is_err());
        assert!(validate_env_bin(OsStr::new("   ")).is_err());
        assert!(validate_env_bin(OsStr::new("bad\u{202E}bin")).is_err());
        assert!(validate_env_bin(OsStr::new("/nonexistent-srx-sn-worker-check")).is_err());
    }

    #[test]
    fn validate_env_bin_and_config_bin_reject_symlinks_fillers_oversized_and_non_utf8()
    -> Result<(), String> {
        use std::ffi::OsStr;
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = env::temp_dir().join(format!("sn-lsp-worker-bin-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let regular = dir.join("fake_srx_sn");
        fs::write(&regular, b"stub").map_err(|e| e.to_string())?;

        assert_eq!(validate_env_bin(regular.as_os_str())?, regular);
        let ok_cfg = WorkerClientConfig {
            bin: Some(regular.clone()),
            ..WorkerClientConfig::default()
        };
        assert_eq!(resolve_worker_bin(&ok_cfg)?, regular);

        let oversized = "a".repeat(MAX_WORKER_PATH_BYTES + 1);
        for bad in [
            "bad\u{3164}bin",
            "bad\u{180E}bin",
            "bad\u{FE00}bin",
            "bad\u{E0100}bin",
            oversized.as_str(),
        ] {
            assert!(validate_env_bin(OsStr::new(bad)).is_err());
            let bad_cfg = WorkerClientConfig {
                bin: Some(PathBuf::from(bad)),
                ..WorkerClientConfig::default()
            };
            assert!(resolve_worker_bin(&bad_cfg).is_err());
        }

        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt as _;
            use std::os::unix::fs::symlink;

            let link = dir.join("link_srx_sn");
            symlink(&regular, &link).map_err(|e| e.to_string())?;
            assert!(validate_env_bin(link.as_os_str()).is_err());
            let link_cfg = WorkerClientConfig {
                bin: Some(link),
                ..WorkerClientConfig::default()
            };
            assert!(resolve_worker_bin(&link_cfg).is_err());

            let link_dir = dir.join("link_dir");
            symlink(&dir, &link_dir).map_err(|e| e.to_string())?;
            let via_link_dir = link_dir.join("fake_srx_sn");
            assert!(validate_env_bin(via_link_dir.as_os_str()).is_err());
            let link_dir_cfg = WorkerClientConfig {
                bin: Some(via_link_dir),
                ..WorkerClientConfig::default()
            };
            assert!(resolve_worker_bin(&link_dir_cfg).is_err());

            let non_utf8 = OsString::from_vec(vec![0xFF, 0xFE]);
            assert!(validate_env_bin(non_utf8.as_os_str()).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn resolve_worker_bin_in_root_prefers_bootstrap_and_recognizes_compiler_sn_root()
    -> Result<(), String> {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = env::temp_dir().join(format!(
            "sn-lsp-bootstrap-root-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("compiler/srx-sn")).map_err(|e| e.to_string())?;
        fs::create_dir_all(root.join("target/bootstrap")).map_err(|e| e.to_string())?;
        fs::create_dir_all(root.join("target/release")).map_err(|e| e.to_string())?;
        fs::write(root.join("Cargo.toml"), "[workspace]\n").map_err(|e| e.to_string())?;
        fs::write(root.join("compiler/srx-sn/sn.toml"), "[package]\n")
            .map_err(|e| e.to_string())?;
        assert!(is_shulni_workspace_root(&root));

        let boot_bin = root.join("target/bootstrap/srx-sn");
        let rel_bin = root.join("target/release/srx-sn");
        fs::write(&boot_bin, b"boot").map_err(|e| e.to_string())?;
        fs::write(&rel_bin, b"rel").map_err(|e| e.to_string())?;
        assert_eq!(
            find_workspace_worker_bin(&root, "srx-sn")?,
            Some(boot_bin.clone())
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            fs::remove_file(&boot_bin).map_err(|e| e.to_string())?;
            symlink(&rel_bin, &boot_bin).map_err(|e| e.to_string())?;
            assert!(find_workspace_worker_bin(&root, "srx-sn").is_err());
        }

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn find_workspace_worker_bin_and_spawn_child_reject_symlinks_and_bad_profile()
    -> Result<(), String> {
        use std::os::unix::fs::symlink;
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = env::temp_dir().join(format!(
            "sn-lsp-worker-hardening-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let outside = root.join("outside");
        let real_bin = outside.join("srx-sn");
        fs::create_dir_all(&outside).map_err(|e| e.to_string())?;
        fs::write(&real_bin, b"stub").map_err(|e| e.to_string())?;

        // Symlinked target/release/srx-sn rejected.
        let ws1 = root.join("ws1");
        fs::create_dir_all(ws1.join("target/release")).map_err(|e| e.to_string())?;
        symlink(&real_bin, ws1.join("target/release/srx-sn")).map_err(|e| e.to_string())?;
        assert!(find_workspace_worker_bin(&ws1, "srx-sn").is_err());

        // Symlinked target/release directory ancestor rejected (even with fallback target/debug).
        let ws2 = root.join("ws2");
        fs::create_dir_all(ws2.join("target/debug")).map_err(|e| e.to_string())?;
        fs::write(ws2.join("target/debug/srx-sn"), b"dbg").map_err(|e| e.to_string())?;
        symlink(&outside, ws2.join("target/release")).map_err(|e| e.to_string())?;
        assert!(find_workspace_worker_bin(&ws2, "srx-sn").is_err());

        // Symlinked target/debug directory ancestor rejected.
        let ws3 = root.join("ws3");
        fs::create_dir_all(ws3.join("target")).map_err(|e| e.to_string())?;
        symlink(&outside, ws3.join("target/debug")).map_err(|e| e.to_string())?;
        assert!(find_workspace_worker_bin(&ws3, "srx-sn").is_err());

        // Symlinked target/ directory to empty dir (target/bootstrap missing) rejected.
        let ws4 = root.join("ws4");
        let empty_dir = root.join("empty");
        fs::create_dir_all(&ws4).map_err(|e| e.to_string())?;
        fs::create_dir_all(&empty_dir).map_err(|e| e.to_string())?;
        symlink(&empty_dir, ws4.join("target")).map_err(|e| e.to_string())?;
        assert!(find_workspace_worker_bin(&ws4, "srx-sn").is_err());

        // validate_env_bin scrubs secrets from error messages.
        let env_err = validate_env_bin(std::ffi::OsStr::new("/nonexistent/SRX-SECRET:wc_canary"))
            .err()
            .unwrap_or_default();
        assert!(
            env_err.contains("[REDACTED:K-INV-12]"),
            "unexpected: {env_err}"
        );
        assert!(!env_err.contains("wc_canary"), "leaked secret: {env_err}");

        // spawn_child rejects leading-dash / whitespace profile and symlinked depot_dir.
        for bad_profile in ["--evil", "host mcu"] {
            let mut sup = WorkerSupervisor::new(WorkerClientConfig {
                bin: Some(real_bin.clone()),
                profile: bad_profile.to_owned(),
                ..WorkerClientConfig::default()
            });
            assert!(
                sup.spawn_child().is_err(),
                "expected spawn_child error for profile={bad_profile:?}"
            );
        }
        let depot_link = root.join("depot_link");
        symlink(&outside, &depot_link).map_err(|e| e.to_string())?;
        let mut sup = WorkerSupervisor::new(WorkerClientConfig {
            bin: Some(real_bin),
            depot_dir: Some(depot_link),
            ..WorkerClientConfig::default()
        });
        assert!(sup.spawn_child().is_err());

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn validate_env_bin_and_config_bin_reject_untrimmed_dash_reserved_ads_and_mixed_separators() {
        for bad in [
            " /tmp/srx-sn",
            "/tmp/srx-sn ",
            "-srx-sn",
            "dir/CON",
            "dir/COM0",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /bin",
            r"dir\CON",
            r"dir\COM0",
            r"dir\out.\bin",
            r"dir\sub \bin",
            r"dir\out:ads",
        ] {
            assert!(
                validate_env_bin(std::ffi::OsStr::new(bad)).is_err(),
                "expected validate_env_bin rejection for {bad:?}"
            );
            let cfg = WorkerClientConfig {
                bin: Some(PathBuf::from(bad)),
                ..WorkerClientConfig::default()
            };
            assert!(
                resolve_worker_bin(&cfg).is_err(),
                "expected resolve_worker_bin rejection for {bad:?}"
            );
        }
    }
}
