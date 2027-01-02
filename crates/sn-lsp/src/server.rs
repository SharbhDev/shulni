//! Stateful LSP 3.17 JSON-RPC session dispatcher.

use crate::analysis::{self, DocumentState};
use crate::json::{self, Json};
use crate::profile::LspProfile;
use crate::sha256;
use crate::text_pos::PositionEncoding;
use crate::transport;
use crate::worker_client::{WorkerClientConfig, WorkerSupervisor};
use crate::workspace::{self, WorkspaceScope};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// Maximum number of simultaneously open documents tracked by [`LspServer`].
pub const MAX_OPEN_DOCUMENTS: usize = 512;

/// Maximum UTF-8 byte size permitted for a single open document buffer.
pub const MAX_DOCUMENT_BYTES: usize = transport::MAX_LSP_MESSAGE_BYTES;

/// Maximum watched-file change events processed in one `workspace/didChangeWatchedFiles` notification.
pub const MAX_WATCHED_FILE_CHANGES: usize = 256;

/// Maximum file operation entries processed in one `workspace/did{Create,Rename,Delete}Files` notification.
pub const MAX_FILE_OPERATIONS: usize = 128;

/// Maximum `previousResultIds` entries processed in one `workspace/diagnostic` request.
pub const MAX_WORKSPACE_DIAGNOSTIC_PREVIOUS_IDS: usize = 512;

/// Maximum workspace folders tracked via `initialize` and `workspace/didChangeWorkspaceFolders`.
pub const MAX_WORKSPACE_FOLDERS: usize = 64;

/// Maximum arguments inspected in a single `workspace/executeCommand` request.
pub const MAX_EXECUTE_COMMAND_ARGS: usize = 16;

/// Maximum UTF-8 byte length permitted for a document URI or configured path.
pub const MAX_URI_BYTES: usize = 4_096;

/// Maximum incremental edits accepted in one `textDocument/didChange` notification.
pub const MAX_CONTENT_CHANGES_PER_NOTIFICATION: usize = 4_096;

const MAX_GRAPH_SUMMARY_WIT_CONTRACT_BYTES: usize = 128;
const MAX_GRAPH_SUMMARY_ERROR_BYTES: usize = 512;
const MAX_GRAPH_SUMMARY_COUNT: i64 = 10_000_000;

fn is_invisible_or_control(ch: char) -> bool {
    ch.is_control() || crate::scrub::is_disallowed_invisible(ch)
}

fn is_valid_lsp_uri(uri: &str) -> bool {
    if uri.is_empty() || uri.len() > MAX_URI_BYTES || uri.chars().any(is_invisible_or_control) {
        return false;
    }
    let decoded = analysis::uri_to_path(uri);
    !decoded.is_empty() && !decoded.chars().any(is_invisible_or_control)
}

fn is_valid_config_path(raw: &str) -> bool {
    !raw.is_empty() && raw.len() <= MAX_URI_BYTES && !raw.chars().any(is_invisible_or_control)
}

fn file_operation_registration() -> Json {
    Json::obj([(
        "filters",
        Json::Array(vec![Json::obj([
            ("scheme", Json::s("file")),
            ("pattern", Json::obj([("glob", Json::s("**/*.{sn,toml}"))])),
        ])]),
    )])
}

fn record_affected_uri(
    uri: &str,
    changed_paths: &mut BTreeSet<PathBuf>,
    affected_manifests: &mut BTreeSet<PathBuf>,
    any_manifest_changed: &mut bool,
) -> bool {
    if !is_valid_lsp_uri(uri) {
        return false;
    }
    let raw_path = analysis::uri_to_path(uri);
    let path = Path::new(&raw_path);
    let is_manifest = path.file_name().and_then(|n| n.to_str()) == Some("sn.toml");
    let is_sn = raw_path.ends_with(".sn");
    if !is_sn && !is_manifest {
        return false;
    }
    let norm = workspace::normalize_path(path);
    if is_manifest {
        *any_manifest_changed = true;
        affected_manifests.insert(norm.clone());
    } else if let Some(m) = workspace::find_package_manifest(&norm) {
        affected_manifests.insert(workspace::normalize_path(&m));
    }
    changed_paths.insert(norm);
    true
}

/// In-memory and stdio-capable Shulni LSP server.
#[derive(Debug)]
pub struct LspServer {
    docs: BTreeMap<String, DocumentState>,
    semantic_token_cache: BTreeMap<String, (String, Vec<u32>)>,
    workspace_root: Option<PathBuf>,
    workspace_folders: Vec<PathBuf>,
    depot_dir: Option<PathBuf>,
    profile: LspProfile,
    worker: Option<WorkerSupervisor>,
    position_encoding: PositionEncoding,
    analysis_runs: u64,
    watched_generation: u64,
    initialized: bool,
    shutdown_requested: bool,
    exit_code: Option<u8>,
}

impl Default for LspServer {
    fn default() -> Self {
        Self::new(LspProfile::HostOsSlab)
    }
}

impl LspServer {
    /// Creates a new LSP server configured with `profile`.
    pub fn new(profile: impl Into<LspProfile>) -> Self {
        Self::with_depot(profile, None)
    }

    /// Creates a new LSP server configured with `profile` and an optional offline `depot_dir`.
    pub fn with_depot(profile: impl Into<LspProfile>, depot_dir: Option<PathBuf>) -> Self {
        Self {
            docs: BTreeMap::new(),
            semantic_token_cache: BTreeMap::new(),
            workspace_root: None,
            workspace_folders: Vec::new(),
            depot_dir,
            profile: profile.into(),
            worker: None,
            position_encoding: PositionEncoding::default(),
            analysis_runs: 0,
            watched_generation: 0,
            initialized: false,
            shutdown_requested: false,
            exit_code: None,
        }
    }

    /// Creates a new LSP server backed by a supervised `srx-sn worker --stdio` subprocess.
    pub fn with_worker(
        profile: impl Into<LspProfile>,
        depot_dir: Option<PathBuf>,
        mut worker_config: WorkerClientConfig,
    ) -> Self {
        let prof = profile.into();
        if worker_config.profile.is_empty() || worker_config.profile == "host" {
            worker_config.profile = prof.as_cli_flag().to_owned();
        }
        if worker_config.depot_dir.is_none() {
            worker_config.depot_dir.clone_from(&depot_dir);
        }
        let mut server = Self::with_depot(prof, depot_dir);
        server.worker = Some(WorkerSupervisor::new(worker_config));
        server
    }

    /// Returns `true` when the attached worker exhausted its restart budget.
    pub fn worker_is_degraded(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(WorkerSupervisor::is_degraded)
    }

    /// Returns the restart count of the attached worker subprocess, or `0` when disabled.
    pub fn worker_restart_count(&self) -> u32 {
        self.worker
            .as_ref()
            .map_or(0, WorkerSupervisor::restart_count)
    }

    /// Forcefully stops the attached worker subprocess (for tests and graceful teardown).
    pub fn terminate_worker(&mut self) {
        if let Some(ref mut worker) = self.worker {
            worker.terminate_child();
        }
    }

    fn diagnostic_result_id(&self, uri: &str, doc: &DocumentState) -> String {
        let depot = self
            .depot_dir
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let root = self
            .workspace_root
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mut material = format!(
            "uri={uri}\nver={}\nhash={}\ngen={}\nprof={:?}\ndepot={depot}\nroot={root}\n",
            doc.version, doc.content_hash, self.watched_generation, self.profile
        );
        for folder in &self.workspace_folders {
            material.push_str("folder=");
            material.push_str(&folder.display().to_string());
            material.push('\n');
        }
        for (other_uri, other_doc) in &self.docs {
            material.push_str(other_uri);
            material.push(':');
            material.push_str(&other_doc.content_hash);
            material.push('\n');
        }
        sha256::sha256_hex(material.as_bytes())
    }

    /// Returns the number of full document analysis executions performed in this session.
    pub const fn analysis_runs(&self) -> u64 {
        self.analysis_runs
    }

    /// Returns the active offline depot directory, if configured.
    pub fn depot_dir(&self) -> Option<&Path> {
        self.depot_dir.as_deref()
    }

    /// Returns the active workspace folders in registration order.
    pub fn workspace_folders(&self) -> &[PathBuf] {
        &self.workspace_folders
    }

    fn semantic_token_result_id(&self, uri: &str, doc: &DocumentState) -> String {
        let material = format!(
            "st\nuri={uri}\nver={}\nhash={}\nenc={}\n",
            doc.version,
            doc.content_hash,
            self.position_encoding.as_str()
        );
        sha256::sha256_hex(material.as_bytes())
    }

    fn workspace_scope(&self) -> WorkspaceScope<'_> {
        WorkspaceScope {
            open_docs: &self.docs,
            workspace_root: self.workspace_root.as_deref(),
            workspace_folders: &self.workspace_folders,
            depot_dir: self.depot_dir.as_deref(),
            position_encoding: self.position_encoding,
        }
    }

    #[cfg(any(feature = "in-process-oracle", test))]
    fn graph_summary_rel_path(&self, raw_path: &str) -> String {
        let join_normal_components = |p: &Path| -> Option<String> {
            let parts: Vec<&str> = p
                .components()
                .filter_map(|c| match c {
                    std::path::Component::Normal(s) => s.to_str(),
                    _ => None,
                })
                .filter(|s| !s.is_empty())
                .collect();
            if parts.is_empty() {
                return None;
            }
            let joined = parts.join("/");
            if joined.contains(':') {
                None
            } else {
                Some(joined)
            }
        };

        let norm = workspace::normalize_path(Path::new(raw_path));
        for folder in self
            .workspace_folders
            .iter()
            .chain(self.workspace_root.iter())
        {
            let root = workspace::normalize_path(folder);
            if let Ok(rel) = norm.strip_prefix(&root)
                && let Some(joined) = join_normal_components(rel)
            {
                return joined;
            }
        }
        let has_leading_sep = raw_path.starts_with('/') || raw_path.starts_with('\\');
        if !has_leading_sep
            && !norm.has_root()
            && norm.is_relative()
            && let Some(joined) = join_normal_components(&norm)
        {
            return joined;
        }
        norm.file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty() && !s.contains(':') && !s.contains('/') && !s.contains('\\'))
            .map(str::to_owned)
            .unwrap_or_else(|| "unnamed.sn".to_owned())
    }

    fn open_overlays(&self) -> BTreeMap<PathBuf, String> {
        self.docs
            .values()
            .map(|d| {
                (
                    workspace::normalize_path(Path::new(&d.path)),
                    d.text.clone(),
                )
            })
            .collect()
    }

    fn remove_open_doc_by_uri_or_norm(&mut self, uri: &str) -> Option<(String, DocumentState)> {
        if let Some(doc) = self.docs.remove(uri) {
            self.semantic_token_cache.remove(uri);
            return Some((uri.to_owned(), doc));
        }
        let target_raw = analysis::uri_to_path(uri);
        if target_raw.is_empty() {
            return None;
        }
        let target_norm = workspace::normalize_path(Path::new(&target_raw));
        let matched_key = self
            .docs
            .iter()
            .find(|(_, d)| workspace::normalize_path(Path::new(&d.path)) == target_norm)
            .map(|(k, _)| k.clone())?;
        let doc = self.docs.remove(&matched_key)?;
        self.semantic_token_cache.remove(&matched_key);
        Some((matched_key, doc))
    }

    fn analyze_with_overlays(
        &mut self,
        uri: &str,
        version: i64,
        text: String,
        overlays: &BTreeMap<PathBuf, String>,
    ) -> DocumentState {
        self.analysis_runs = self.analysis_runs.saturating_add(1);
        let mut state = analysis::analyze_document_with_overlays(
            uri,
            version,
            text,
            self.profile,
            self.depot_dir.as_deref(),
            overlays,
        );
        state.position_encoding = self.position_encoding;
        state
    }

    fn refresh_sibling_package_docs(
        &mut self,
        changed_uri: &str,
        changed_path: &Path,
        manifest: &Path,
    ) -> Vec<String> {
        let changed_norm = workspace::normalize_path(changed_path);
        let pkg_files: BTreeSet<PathBuf> =
            workspace::collect_package_files_with_depot(manifest, self.depot_dir.as_deref())
                .into_iter()
                .map(|p| workspace::normalize_path(&p))
                .collect();
        let mut siblings: Vec<(String, i64, String)> = Vec::new();
        for (sib_uri, doc) in &self.docs {
            if sib_uri == changed_uri {
                continue;
            }
            let sib_path = Path::new(&doc.path);
            let sib_norm = workspace::normalize_path(sib_path);
            let sib_manifest = workspace::find_package_manifest(sib_path);
            let related = pkg_files.contains(&sib_norm)
                || sib_manifest.as_deref() == Some(manifest)
                || sib_manifest.as_ref().is_some_and(|sm| {
                    workspace::collect_package_files_with_depot(sm, self.depot_dir.as_deref())
                        .into_iter()
                        .any(|p| workspace::normalize_path(&p) == changed_norm)
                });
            if related {
                siblings.push((sib_uri.clone(), doc.version, doc.text.clone()));
            }
        }
        if siblings.is_empty() {
            return Vec::new();
        }
        let overlays = self.open_overlays();
        let mut out = Vec::with_capacity(siblings.len());
        for (sib_uri, sib_version, sib_text) in siblings {
            let state = self.analyze_with_overlays(&sib_uri, sib_version, sib_text, &overlays);
            out.push(publish_diagnostics(
                &sib_uri,
                Some(sib_version),
                analysis::diagnostics_json(&state),
            ));
            self.docs.insert(sib_uri, state);
        }
        out
    }

    fn refresh_affected_open_docs(
        &mut self,
        changed_paths: &BTreeSet<PathBuf>,
        affected_manifests: &BTreeSet<PathBuf>,
        any_manifest_changed: bool,
        skip_uris: &BTreeSet<String>,
    ) -> Vec<String> {
        let to_refresh: Vec<(String, i64, String)> = self
            .docs
            .iter()
            .filter_map(|(u, d)| {
                if skip_uris.contains(u) {
                    return None;
                }
                let dp = workspace::normalize_path(Path::new(&d.path));
                let in_changed = changed_paths.contains(&dp);
                let in_manifest = workspace::find_package_manifest(&dp)
                    .is_some_and(|m| affected_manifests.contains(&workspace::normalize_path(&m)));
                let fallback_all = affected_manifests.is_empty() && any_manifest_changed;
                if in_changed || in_manifest || fallback_all {
                    Some((u.clone(), d.version, d.text.clone()))
                } else {
                    None
                }
            })
            .collect();
        let overlays = self.open_overlays();
        let mut out = Vec::with_capacity(to_refresh.len());
        for (u, version, text) in to_refresh {
            let state = self.analyze_with_overlays(&u, version, text, &overlays);
            out.push(publish_diagnostics(
                &u,
                Some(version),
                analysis::diagnostics_json(&state),
            ));
            self.docs.insert(u, state);
        }
        out
    }

    /// Returns the active [`LspProfile`].
    pub const fn profile(&self) -> LspProfile {
        self.profile
    }

    /// Returns `Some(code)` once an `exit` notification has been processed.
    pub const fn exit_code(&self) -> Option<u8> {
        self.exit_code
    }

    /// Drives the LSP loop over `Content-Length`-framed `reader` and `writer`.
    pub fn run_stdio<R: BufRead, W: Write>(
        &mut self,
        reader: &mut R,
        writer: &mut W,
    ) -> Result<u8, String> {
        while let Some(raw) = transport::read_message(reader)? {
            for outgoing in self.handle_message(&raw) {
                transport::write_message(writer, &outgoing)?;
            }
            if let Some(code) = self.exit_code {
                return Ok(code);
            }
        }
        Ok(if self.shutdown_requested { 0 } else { 1 })
    }

    /// Handles one raw JSON-RPC message and returns zero or more serialized outgoing messages.
    pub fn handle_message(&mut self, raw_json: &str) -> Vec<String> {
        let msg = match json::parse_json(raw_json) {
            Ok(val) => val,
            Err(err) => {
                return vec![error_response(
                    Json::Null,
                    -32700,
                    &format!("Parse error: {err}"),
                )];
            }
        };
        if !matches!(msg, Json::Object(_)) {
            return vec![error_response(
                Json::Null,
                -32600,
                "Invalid Request: expected JSON object.",
            )];
        }
        let Some(method) = msg.get("method").and_then(Json::as_str) else {
            return Vec::new();
        };
        let id = msg.get("id").cloned();
        let params = msg.get("params");
        let request_id = id.clone();
        self.dispatch(method, id, params)
            .into_iter()
            .filter_map(|outgoing| fit_message_limit(outgoing, request_id.as_ref()))
            .collect()
    }

    fn dispatch(&mut self, method: &str, id: Option<Json>, params: Option<&Json>) -> Vec<String> {
        if self.shutdown_requested && method != "exit" {
            return match id {
                Some(req_id) => vec![error_response(
                    req_id,
                    -32600,
                    "InvalidRequest: server is shutting down",
                )],
                None => Vec::new(),
            };
        }
        match method {
            "initialize" => {
                if let Some(prof_str) = params
                    .and_then(|p| p.get("initializationOptions"))
                    .and_then(|o| o.get("profile"))
                    .and_then(Json::as_str)
                {
                    self.profile = match prof_str {
                        "rp2350" | "mcu" | "McuStaticVault" | "McuRp2350" => {
                            LspProfile::McuStaticVault
                        }
                        _ => LspProfile::HostOsSlab,
                    };
                }
                if let Some(depot_str) = params
                    .and_then(|p| p.get("initializationOptions"))
                    .and_then(|o| o.get("depotDir").or_else(|| o.get("depot")))
                    .and_then(Json::as_str)
                    .filter(|s| is_valid_config_path(s))
                {
                    self.depot_dir = Some(PathBuf::from(depot_str));
                }
                if let Some(root_uri) = params
                    .and_then(|p| p.get("rootUri"))
                    .and_then(Json::as_str)
                    .filter(|s| is_valid_lsp_uri(s))
                {
                    let root_path = analysis::uri_to_path(root_uri);
                    if !root_path.is_empty() {
                        self.workspace_root = Some(PathBuf::from(root_path));
                    }
                } else if let Some(root_path) = params
                    .and_then(|p| p.get("rootPath"))
                    .and_then(Json::as_str)
                    .filter(|s| is_valid_config_path(s))
                {
                    self.workspace_root = Some(PathBuf::from(root_path));
                }
                if let Some(folders) = params
                    .and_then(|p| p.get("workspaceFolders"))
                    .and_then(Json::as_array)
                {
                    self.workspace_folders.clear();
                    let mut seen_norm: BTreeSet<PathBuf> = BTreeSet::new();
                    for f in folders.iter().take(MAX_WORKSPACE_FOLDERS) {
                        let Some(uri) = f
                            .get("uri")
                            .and_then(Json::as_str)
                            .filter(|s| is_valid_lsp_uri(s))
                        else {
                            continue;
                        };
                        let raw_path = analysis::uri_to_path(uri);
                        if raw_path.is_empty() {
                            continue;
                        }
                        let path = PathBuf::from(raw_path);
                        let norm = workspace::normalize_path(&path);
                        if seen_norm.insert(norm) {
                            self.workspace_folders.push(path);
                        }
                    }
                }
                if self.workspace_root.is_none() {
                    self.workspace_root = self.workspace_folders.first().cloned();
                } else if self.workspace_folders.is_empty()
                    && let Some(root) = &self.workspace_root
                {
                    self.workspace_folders.push(root.clone());
                }
                let offered = params
                    .and_then(|p| p.get("capabilities"))
                    .and_then(|c| c.get("general"))
                    .and_then(|g| g.get("positionEncodings"))
                    .and_then(Json::as_array)
                    .unwrap_or_default();
                self.position_encoding =
                    PositionEncoding::negotiate(offered.iter().filter_map(Json::as_str));
                self.initialized = true;
                let result = Json::obj([
                    (
                        "capabilities",
                        Json::obj([
                            ("positionEncoding", Json::s(self.position_encoding.as_str())),
                            (
                                "textDocumentSync",
                                Json::obj([
                                    ("openClose", Json::Bool(true)),
                                    ("change", Json::Number(2)),
                                    ("willSave", Json::Bool(true)),
                                    ("willSaveWaitUntil", Json::Bool(true)),
                                    ("save", Json::obj([("includeText", Json::Bool(true))])),
                                ]),
                            ),
                            ("hoverProvider", Json::Bool(true)),
                            ("documentHighlightProvider", Json::Bool(true)),
                            ("foldingRangeProvider", Json::Bool(true)),
                            (
                                "renameProvider",
                                Json::obj([("prepareProvider", Json::Bool(true))]),
                            ),
                            ("documentSymbolProvider", Json::Bool(true)),
                            (
                                "workspaceSymbolProvider",
                                Json::obj([("resolveProvider", Json::Bool(true))]),
                            ),
                            ("monikerProvider", Json::Bool(true)),
                            ("definitionProvider", Json::Bool(true)),
                            ("declarationProvider", Json::Bool(true)),
                            ("typeDefinitionProvider", Json::Bool(true)),
                            ("implementationProvider", Json::Bool(true)),
                            ("selectionRangeProvider", Json::Bool(true)),
                            ("linkedEditingRangeProvider", Json::Bool(true)),
                            ("callHierarchyProvider", Json::Bool(true)),
                            ("typeHierarchyProvider", Json::Bool(true)),
                            (
                                "diagnosticProvider",
                                Json::obj([
                                    ("interFileDependencies", Json::Bool(true)),
                                    ("workspaceDiagnostics", Json::Bool(true)),
                                ]),
                            ),
                            ("referencesProvider", Json::Bool(true)),
                            ("documentFormattingProvider", Json::Bool(true)),
                            (
                                "documentOnTypeFormattingProvider",
                                Json::obj([
                                    ("firstTriggerCharacter", Json::s("}")),
                                    ("moreTriggerCharacter", Json::Array(vec![Json::s("\n")])),
                                ]),
                            ),
                            (
                                "codeActionProvider",
                                Json::obj([
                                    ("resolveProvider", Json::Bool(true)),
                                    (
                                        "codeActionKinds",
                                        Json::Array(vec![
                                            Json::s("quickfix"),
                                            Json::s("source.organizeImports"),
                                        ]),
                                    ),
                                ]),
                            ),
                            (
                                "executeCommandProvider",
                                Json::obj([(
                                    "commands",
                                    Json::Array(vec![
                                        Json::s("sn-lsp.organizeImports"),
                                        Json::s("sn-lsp.formatDocument"),
                                        Json::s("sn-lsp.graphSummary"),
                                    ]),
                                )]),
                            ),
                            (
                                "documentLinkProvider",
                                Json::obj([("resolveProvider", Json::Bool(true))]),
                            ),
                            (
                                "codeLensProvider",
                                Json::obj([("resolveProvider", Json::Bool(true))]),
                            ),
                            (
                                "inlayHintProvider",
                                Json::obj([("resolveProvider", Json::Bool(true))]),
                            ),
                            (
                                "signatureHelpProvider",
                                Json::obj([(
                                    "triggerCharacters",
                                    Json::Array(vec![Json::s("("), Json::s(",")]),
                                )]),
                            ),
                            (
                                "semanticTokensProvider",
                                Json::obj([
                                    (
                                        "legend",
                                        Json::obj([
                                            (
                                                "tokenTypes",
                                                Json::Array(
                                                    analysis::SEMANTIC_TOKEN_TYPES
                                                        .iter()
                                                        .map(|s| Json::s(*s))
                                                        .collect(),
                                                ),
                                            ),
                                            (
                                                "tokenModifiers",
                                                Json::Array(
                                                    analysis::SEMANTIC_TOKEN_MODIFIERS
                                                        .iter()
                                                        .map(|s| Json::s(*s))
                                                        .collect(),
                                                ),
                                            ),
                                        ]),
                                    ),
                                    ("full", Json::obj([("delta", Json::Bool(true))])),
                                    ("range", Json::Bool(true)),
                                ]),
                            ),
                            (
                                "completionProvider",
                                Json::obj([
                                    ("resolveProvider", Json::Bool(true)),
                                    (
                                        "triggerCharacters",
                                        Json::Array(vec![
                                            Json::s(":"),
                                            Json::s("."),
                                            Json::s("{"),
                                            Json::s("@"),
                                        ]),
                                    ),
                                ]),
                            ),
                            (
                                "workspace",
                                Json::obj([
                                    (
                                        "workspaceFolders",
                                        Json::obj([
                                            ("supported", Json::Bool(true)),
                                            ("changeNotifications", Json::Bool(true)),
                                        ]),
                                    ),
                                    (
                                        "fileOperations",
                                        Json::obj([
                                            ("didCreate", file_operation_registration()),
                                            ("willRename", file_operation_registration()),
                                            ("didRename", file_operation_registration()),
                                            ("didDelete", file_operation_registration()),
                                        ]),
                                    ),
                                ]),
                            ),
                        ]),
                    ),
                    (
                        "serverInfo",
                        Json::obj([
                            ("name", Json::s("sn-lsp")),
                            ("version", Json::s(env!("CARGO_PKG_VERSION"))),
                        ]),
                    ),
                ]);
                reply_ok(id, result)
            }
            "initialized" | "$/cancelRequest" => Vec::new(),
            "shutdown" => {
                self.shutdown_requested = true;
                reply_ok(id, Json::Null)
            }
            "exit" => {
                self.exit_code = Some(if self.shutdown_requested { 0 } else { 1 });
                Vec::new()
            }
            "textDocument/didOpen" => {
                let Some(td) = params.and_then(|p| p.get("textDocument")) else {
                    return Vec::new();
                };
                let (Some(uri), Some(text)) = (
                    td.get("uri").and_then(Json::as_str),
                    td.get("text").and_then(Json::as_str),
                ) else {
                    return Vec::new();
                };
                if !is_valid_lsp_uri(uri)
                    || text.len() > MAX_DOCUMENT_BYTES
                    || (!self.docs.contains_key(uri) && self.docs.len() >= MAX_OPEN_DOCUMENTS)
                {
                    return Vec::new();
                }
                let version = td.get("version").and_then(Json::as_i64).unwrap_or(1);
                let overlays = self.open_overlays();
                let state = self.analyze_with_overlays(uri, version, text.to_owned(), &overlays);
                let changed_path = PathBuf::from(&state.path);
                let worker_diags = self.sync_worker_overlay(&state.path, version, text);
                let diags = worker_diags.unwrap_or_else(|| analysis::diagnostics_json(&state));
                let mut out = vec![publish_diagnostics(uri, Some(version), diags)];
                self.docs.insert(uri.to_owned(), state);
                if let Some(manifest) = workspace::find_package_manifest(&changed_path) {
                    out.extend(self.refresh_sibling_package_docs(uri, &changed_path, &manifest));
                }
                out
            }
            "textDocument/didChange" => {
                let Some(uri) = params
                    .and_then(|p| p.get("textDocument"))
                    .and_then(|td| td.get("uri"))
                    .and_then(Json::as_str)
                else {
                    return Vec::new();
                };
                let version = params
                    .and_then(|p| p.get("textDocument"))
                    .and_then(|td| td.get("version"))
                    .and_then(Json::as_i64)
                    .unwrap_or(1);
                let Some(changes) = params
                    .and_then(|p| p.get("contentChanges"))
                    .and_then(Json::as_array)
                else {
                    return Vec::new();
                };
                if !is_valid_lsp_uri(uri)
                    || changes.len() > MAX_CONTENT_CHANGES_PER_NOTIFICATION
                    || (!self.docs.contains_key(uri) && self.docs.len() >= MAX_OPEN_DOCUMENTS)
                {
                    return Vec::new();
                }
                let mut current_text = self
                    .docs
                    .get(uri)
                    .map(|d| d.text.clone())
                    .unwrap_or_default();
                for ch in changes {
                    let Some(new_text) = ch.get("text").and_then(Json::as_str) else {
                        return Vec::new();
                    };
                    if new_text.len() > MAX_DOCUMENT_BYTES {
                        return Vec::new();
                    }
                    let range = match ch.get("range") {
                        None | Some(Json::Null) => None,
                        Some(raw_range) => {
                            let Some((sl, sc, el, ec)) = parse_range(Some(raw_range)) else {
                                return Vec::new();
                            };
                            if (sl, sc) > (el, ec) {
                                return Vec::new();
                            }
                            Some((sl, sc, el, ec))
                        }
                    };
                    let next_text = analysis::apply_text_change(
                        &current_text,
                        range,
                        new_text,
                        self.position_encoding,
                    );
                    if next_text.len() > MAX_DOCUMENT_BYTES {
                        return Vec::new();
                    }
                    current_text = next_text;
                }
                let new_hash = sha256::sha256_hex(current_text.as_bytes());
                let is_degraded = self.worker_is_degraded();
                if let Some(existing) = self.docs.get_mut(uri)
                    && existing.content_hash == new_hash
                {
                    existing.version = version;
                    let diags = if is_degraded {
                        degraded_lsp_diagnostics()
                    } else {
                        analysis::diagnostics_json(existing)
                    };
                    return vec![publish_diagnostics(uri, Some(version), diags)];
                }
                let overlays = self.open_overlays();
                let state = self.analyze_with_overlays(uri, version, current_text, &overlays);
                let changed_path = PathBuf::from(&state.path);
                let worker_diags = self.sync_worker_overlay(&state.path, version, &state.text);
                let diags = worker_diags.unwrap_or_else(|| analysis::diagnostics_json(&state));
                let mut out = vec![publish_diagnostics(uri, Some(version), diags)];
                self.docs.insert(uri.to_owned(), state);
                if let Some(manifest) = workspace::find_package_manifest(&changed_path) {
                    out.extend(self.refresh_sibling_package_docs(uri, &changed_path, &manifest));
                }
                out
            }
            "textDocument/willSave" => Vec::new(),
            "textDocument/willSaveWaitUntil" => {
                let res = match extract_uri(params) {
                    Some(u) => {
                        let doc_info = self.docs.get(u).map(|d| {
                            (
                                d.path.clone(),
                                d.version.max(0) as u64,
                                analysis::document_end_position(&d.text, d.position_encoding),
                            )
                        });
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver, (end_line, end_char))), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Array(Vec::new()))
                                } else {
                                    match worker.lsp_query("formatting", &path, 0, 0, Some(ver)) {
                                        Ok(_) if worker.is_degraded() => {
                                            Some(Json::Array(Vec::new()))
                                        }
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            let payload = resp.get("payload");
                                            if payload
                                                .and_then(|p| p.get("changed"))
                                                .and_then(Json::as_bool)
                                                == Some(false)
                                            {
                                                Some(Json::Array(Vec::new()))
                                            } else {
                                                payload
                                                    .and_then(|p| p.get("formatted"))
                                                    .and_then(Json::as_str)
                                                    .filter(|formatted| {
                                                        formatted.len() <= MAX_DOCUMENT_BYTES
                                                    })
                                                    .map(|formatted| {
                                                        Json::Array(vec![Json::obj([
                                                            (
                                                                "range",
                                                                lsp_point_range(
                                                                    0,
                                                                    0,
                                                                    end_line as i64,
                                                                    end_char as i64,
                                                                ),
                                                            ),
                                                            (
                                                                "newText",
                                                                Json::s(formatted.to_owned()),
                                                            ),
                                                        ])])
                                                    })
                                            }
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => self
                                .docs
                                .get(u)
                                .map(analysis::will_save_wait_until_json)
                                .unwrap_or_else(|| Json::Array(Vec::new())),
                        }
                    }
                    None => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/didSave" => {
                let Some(uri) = params
                    .and_then(|p| p.get("textDocument"))
                    .and_then(|td| td.get("uri"))
                    .and_then(Json::as_str)
                else {
                    return Vec::new();
                };
                let saved_text = params
                    .and_then(|p| p.get("text"))
                    .and_then(Json::as_str)
                    .map(str::to_owned)
                    .or_else(|| self.docs.get(uri).map(|d| d.text.clone()));
                let Some(text) = saved_text else {
                    return Vec::new();
                };
                if !is_valid_lsp_uri(uri)
                    || text.len() > MAX_DOCUMENT_BYTES
                    || (!self.docs.contains_key(uri) && self.docs.len() >= MAX_OPEN_DOCUMENTS)
                {
                    return Vec::new();
                }
                let new_hash = sha256::sha256_hex(text.as_bytes());
                if let Some(existing) = self.docs.get(uri)
                    && existing.content_hash == new_hash
                {
                    let diags = if self.worker_is_degraded() {
                        degraded_lsp_diagnostics()
                    } else {
                        analysis::diagnostics_json(existing)
                    };
                    return vec![publish_diagnostics(uri, Some(existing.version), diags)];
                }
                let version = self.docs.get(uri).map(|d| d.version).unwrap_or(1);
                let overlays = self.open_overlays();
                let state = self.analyze_with_overlays(uri, version, text, &overlays);
                let changed_path = PathBuf::from(&state.path);
                let worker_diags = self.sync_worker_overlay(&state.path, version, &state.text);
                let diags = worker_diags.unwrap_or_else(|| analysis::diagnostics_json(&state));
                let mut out = vec![publish_diagnostics(uri, Some(version), diags)];
                self.docs.insert(uri.to_owned(), state);
                if let Some(manifest) = workspace::find_package_manifest(&changed_path) {
                    out.extend(self.refresh_sibling_package_docs(uri, &changed_path, &manifest));
                }
                out
            }
            "textDocument/didClose" => {
                let Some(uri) = params
                    .and_then(|p| p.get("textDocument"))
                    .and_then(|td| td.get("uri"))
                    .and_then(Json::as_str)
                else {
                    return Vec::new();
                };
                if !is_valid_lsp_uri(uri) {
                    return Vec::new();
                }
                let removed = self.docs.remove(uri);
                self.semantic_token_cache.remove(uri);
                let mut out = vec![publish_diagnostics(uri, None, Json::Array(Vec::new()))];
                if let Some(doc) = removed {
                    if let Some(ref mut worker) = self.worker {
                        let _ = worker.remove_overlay(&doc.path, doc.version.max(0) as u64);
                    }
                    let changed_path = PathBuf::from(&doc.path);
                    if let Some(manifest) = workspace::find_package_manifest(&changed_path) {
                        out.extend(self.refresh_sibling_package_docs(
                            uri,
                            &changed_path,
                            &manifest,
                        ));
                    }
                }
                out
            }
            "textDocument/documentSymbol" => {
                let res = match extract_uri(params) {
                    Some(u) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Array(Vec::new()))
                                } else {
                                    match worker.lsp_query(
                                        "document_symbols",
                                        &path,
                                        0,
                                        0,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => {
                                            Some(Json::Array(Vec::new()))
                                        }
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            let items: Vec<Json> = resp
                                                .get("payload")
                                                .and_then(|p| p.get("symbols"))
                                                .and_then(Json::as_array)
                                                .map(|arr| {
                                                    arr.iter()
                                                        .take(MAX_WORKER_ITEMS)
                                                        .filter_map(|e| {
                                                            let name = sanitize_worker_text(
                                                                e.get("name")
                                                                    .and_then(Json::as_str)?,
                                                            );
                                                            let detail = sanitize_worker_text(
                                                                e.get("detail")
                                                                    .and_then(Json::as_str)
                                                                    .unwrap_or(""),
                                                            );
                                                            let kind = e
                                                                .get("kind")
                                                                .and_then(Json::as_i64)
                                                                .unwrap_or(12);
                                                            let sl = e
                                                                .get("line")
                                                                .and_then(Json::as_i64)
                                                                .unwrap_or(1)
                                                                .saturating_sub(1)
                                                                .max(0);
                                                            let sc = e
                                                                .get("col")
                                                                .and_then(Json::as_i64)
                                                                .unwrap_or(1)
                                                                .saturating_sub(1)
                                                                .max(0);
                                                            let ec = sc.saturating_add(
                                                                name.chars().count() as i64,
                                                            );
                                                            let range = Json::obj([
                                                                (
                                                                    "start",
                                                                    Json::obj([
                                                                        ("line", Json::Number(sl)),
                                                                        (
                                                                            "character",
                                                                            Json::Number(sc),
                                                                        ),
                                                                    ]),
                                                                ),
                                                                (
                                                                    "end",
                                                                    Json::obj([
                                                                        ("line", Json::Number(sl)),
                                                                        (
                                                                            "character",
                                                                            Json::Number(ec),
                                                                        ),
                                                                    ]),
                                                                ),
                                                            ]);
                                                            Some(Json::obj([
                                                                ("name", Json::s(name)),
                                                                ("detail", Json::s(detail)),
                                                                ("kind", Json::Number(kind)),
                                                                ("range", range.clone()),
                                                                ("selectionRange", range),
                                                            ]))
                                                        })
                                                        .collect()
                                                })
                                                .unwrap_or_default();
                                            Some(Json::Array(items))
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => self
                                .docs
                                .get(u)
                                .map(analysis::document_symbols_json)
                                .unwrap_or_else(|| Json::Array(Vec::new())),
                        }
                    }
                    None => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/hover" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Json::Null
                                } else {
                                    match worker.lsp_query(
                                        "hover",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(resp) if worker.is_degraded() => {
                                            let _ = resp;
                                            Json::Null
                                        }
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            if let Some(val) = resp
                                                .get("payload")
                                                .and_then(|p| p.get("contents"))
                                                .and_then(Json::as_str)
                                            {
                                                Json::obj([(
                                                    "contents",
                                                    Json::obj([
                                                        ("kind", Json::s("markdown")),
                                                        (
                                                            "value",
                                                            Json::s(sanitize_worker_text(val)),
                                                        ),
                                                    ]),
                                                )])
                                            } else {
                                                self.docs
                                                    .get(u)
                                                    .map(|d| analysis::hover_json(d, line, col))
                                                    .unwrap_or(Json::Null)
                                            }
                                        }
                                        _ => self
                                            .docs
                                            .get(u)
                                            .map(|d| analysis::hover_json(d, line, col))
                                            .unwrap_or(Json::Null),
                                    }
                                }
                            }
                            _ => self
                                .docs
                                .get(u)
                                .map(|d| analysis::hover_json(d, line, col))
                                .unwrap_or(Json::Null),
                        }
                    }
                    _ => Json::Null,
                };
                reply_ok(id, res)
            }
            "textDocument/definition" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Null)
                                } else {
                                    match worker.lsp_query(
                                        "definition",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => Some(Json::Null),
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            resp.get("payload")
                                                .and_then(|p| p.get("location"))
                                                .and_then(|loc| worker_location_to_lsp(u, loc))
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => {
                                let scope = self.workspace_scope();
                                self.docs
                                    .get(u)
                                    .map(|d| {
                                        analysis::definition_in_scope_json(d, scope, line, col)
                                    })
                                    .unwrap_or(Json::Null)
                            }
                        }
                    }
                    _ => Json::Null,
                };
                reply_ok(id, res)
            }
            "textDocument/declaration" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Null)
                                } else {
                                    match worker.lsp_query(
                                        "declaration",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => Some(Json::Null),
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            resp.get("payload")
                                                .and_then(|p| p.get("location"))
                                                .and_then(|loc| worker_location_to_lsp(u, loc))
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => {
                                let scope = self.workspace_scope();
                                self.docs
                                    .get(u)
                                    .map(|d| {
                                        analysis::declaration_in_scope_json(d, scope, line, col)
                                    })
                                    .unwrap_or(Json::Null)
                            }
                        }
                    }
                    _ => Json::Null,
                };
                reply_ok(id, res)
            }
            "workspace/symbol" => {
                let query = params
                    .and_then(|p| p.get("query"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                if self.worker.is_some() {
                    if query.len() > MAX_WORKER_RESOLVE_IDENT_BYTES {
                        return reply_ok(id, Json::Array(Vec::new()));
                    }
                    let needle = query.to_ascii_lowercase();
                    let docs_info: Vec<(String, String, u64)> = self
                        .docs
                        .iter()
                        .take(MAX_WORKER_ITEMS)
                        .map(|(u, d)| (u.clone(), d.path.clone(), d.version.max(0) as u64))
                        .collect();
                    let mut hits: Vec<(String, String, i64, Json)> = Vec::new();
                    if let Some(worker) = self.worker.as_mut() {
                        if worker.is_degraded() {
                            return reply_ok(id, Json::Array(Vec::new()));
                        }
                        for (uri, path, ver) in &docs_info {
                            if hits.len() >= MAX_WORKER_ITEMS {
                                break;
                            }
                            let Ok(resp) =
                                worker.lsp_query("document_symbols", path, 0, 0, Some(*ver))
                            else {
                                continue;
                            };
                            if worker.is_degraded() {
                                return reply_ok(id, Json::Array(Vec::new()));
                            }
                            if resp.get("ok").and_then(Json::as_bool) != Some(true) {
                                continue;
                            }
                            for (name, _detail, kind, range) in worker_doc_symbols_to_items(&resp) {
                                if needle.is_empty() || name.to_ascii_lowercase().contains(&needle)
                                {
                                    hits.push((name, uri.clone(), kind, range));
                                }
                            }
                        }
                    }
                    hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                    hits.truncate(MAX_WORKER_ITEMS);
                    let arr = hits
                        .into_iter()
                        .map(|(name, uri, kind, range)| {
                            Json::obj([
                                ("name", Json::s(name.clone())),
                                ("kind", Json::Number(kind)),
                                (
                                    "location",
                                    Json::obj([("uri", Json::s(uri.clone())), ("range", range)]),
                                ),
                                (
                                    "data",
                                    Json::obj([("uri", Json::s(uri)), ("name", Json::s(name))]),
                                ),
                            ])
                        })
                        .collect();
                    return reply_ok(id, Json::Array(arr));
                }
                let res = analysis::workspace_symbols_in_scope_json(self.workspace_scope(), query);
                reply_ok(id, res)
            }
            "workspaceSymbol/resolve" => {
                if self.worker.is_some() {
                    let Some(sym) = params else {
                        return reply_ok(id, Json::Null);
                    };
                    let Json::Object(mut map) = sym.clone() else {
                        return reply_ok(id, sym.clone());
                    };
                    let uri = map
                        .get("data")
                        .and_then(|d| d.get("uri"))
                        .or_else(|| map.get("location").and_then(|l| l.get("uri")))
                        .and_then(Json::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_WORKER_RESOLVE_URI_BYTES)
                        .map(str::to_owned);
                    let name = map
                        .get("data")
                        .and_then(|d| d.get("name"))
                        .or_else(|| map.get("name"))
                        .and_then(Json::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_WORKER_RESOLVE_IDENT_BYTES)
                        .map(str::to_owned);
                    let doc_info = uri.as_deref().and_then(|u| {
                        self.docs
                            .get(u)
                            .map(|d| (u.to_owned(), d.path.clone(), d.version.max(0) as u64))
                    });
                    if let (Some((u, path, ver)), Some(target_name), Some(worker)) =
                        (doc_info, name, self.worker.as_mut())
                        && !worker.is_degraded()
                        && let Ok(resp) =
                            worker.lsp_query("document_symbols", &path, 0, 0, Some(ver))
                        && !worker.is_degraded()
                        && resp.get("ok").and_then(Json::as_bool) == Some(true)
                        && let Some((sym_name, _detail, kind, range)) =
                            worker_doc_symbols_to_items(&resp)
                                .into_iter()
                                .find(|(n, _, _, _)| n == &target_name)
                    {
                        map.insert("name".to_owned(), Json::s(sym_name));
                        map.insert("kind".to_owned(), Json::Number(kind));
                        map.insert(
                            "location".to_owned(),
                            Json::obj([("uri", Json::s(u)), ("range", range)]),
                        );
                    }
                    return reply_ok(id, Json::Object(map));
                }
                let scope = self.workspace_scope();
                let res = params
                    .map(|p| analysis::resolve_workspace_symbol_in_scope_json(p, scope))
                    .unwrap_or(Json::Null);
                reply_ok(id, res)
            }
            "textDocument/references" => {
                let include_decl = params
                    .and_then(|p| p.get("context"))
                    .and_then(|c| c.get("includeDeclaration"))
                    .and_then(Json::as_bool)
                    .unwrap_or(true);
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Array(Vec::new()))
                                } else {
                                    match worker.lsp_query(
                                        "references",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => {
                                            Some(Json::Array(Vec::new()))
                                        }
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            worker_references_to_lsp(u, &resp)
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => {
                                let scope = self.workspace_scope();
                                self.docs
                                    .get(u)
                                    .map(|d| {
                                        analysis::references_in_scope_json(
                                            d,
                                            scope,
                                            line,
                                            col,
                                            include_decl,
                                        )
                                    })
                                    .unwrap_or_else(|| Json::Array(Vec::new()))
                            }
                        }
                    }
                    _ => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/signatureHelp" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Null)
                                } else {
                                    match worker.lsp_query(
                                        "signature_help",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => Some(Json::Null),
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            worker_signature_help_to_lsp(&resp)
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => {
                                let scope = self.workspace_scope();
                                self.docs
                                    .get(u)
                                    .map(|d| {
                                        analysis::signature_help_in_scope_json(d, scope, line, col)
                                    })
                                    .unwrap_or(Json::Null)
                            }
                        }
                    }
                    _ => Json::Null,
                };
                reply_ok(id, res)
            }
            "textDocument/formatting" => {
                let res = match extract_uri(params) {
                    Some(u) => {
                        let doc_info = self.docs.get(u).map(|d| {
                            (
                                d.path.clone(),
                                d.version.max(0) as u64,
                                analysis::document_end_position(&d.text, d.position_encoding),
                            )
                        });
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver, (end_line, end_char))), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Array(Vec::new()))
                                } else {
                                    match worker.lsp_query("formatting", &path, 0, 0, Some(ver)) {
                                        Ok(_) if worker.is_degraded() => {
                                            Some(Json::Array(Vec::new()))
                                        }
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            let payload = resp.get("payload");
                                            if payload
                                                .and_then(|p| p.get("changed"))
                                                .and_then(Json::as_bool)
                                                == Some(false)
                                            {
                                                Some(Json::Array(Vec::new()))
                                            } else {
                                                payload
                                                    .and_then(|p| p.get("formatted"))
                                                    .and_then(Json::as_str)
                                                    .filter(|formatted| {
                                                        formatted.len() <= MAX_DOCUMENT_BYTES
                                                    })
                                                    .map(|formatted| {
                                                        Json::Array(vec![Json::obj([
                                                            (
                                                                "range",
                                                                Json::obj([
                                                                    (
                                                                        "start",
                                                                        Json::obj([
                                                                            (
                                                                                "line",
                                                                                Json::Number(0),
                                                                            ),
                                                                            (
                                                                                "character",
                                                                                Json::Number(0),
                                                                            ),
                                                                        ]),
                                                                    ),
                                                                    (
                                                                        "end",
                                                                        Json::obj([
                                                                            (
                                                                                "line",
                                                                                Json::Number(
                                                                                    end_line as i64,
                                                                                ),
                                                                            ),
                                                                            (
                                                                                "character",
                                                                                Json::Number(
                                                                                    end_char as i64,
                                                                                ),
                                                                            ),
                                                                        ]),
                                                                    ),
                                                                ]),
                                                            ),
                                                            (
                                                                "newText",
                                                                Json::s(formatted.to_owned()),
                                                            ),
                                                        ])])
                                                    })
                                            }
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => self
                                .docs
                                .get(u)
                                .map(analysis::formatting_json)
                                .unwrap_or_else(|| Json::Array(Vec::new())),
                        }
                    }
                    None => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/onTypeFormatting" => {
                let ch = params.and_then(|p| p.get("ch")).and_then(Json::as_str);
                let res = match (extract_uri(params), extract_pos(params), ch) {
                    (Some(u), Some((line, col)), Some(ch)) => {
                        if self.worker.is_some() {
                            if self
                                .worker
                                .as_ref()
                                .is_some_and(WorkerSupervisor::is_degraded)
                            {
                                return reply_ok(id, Json::Array(Vec::new()));
                            }
                            let Some(doc) = self.docs.get(u) else {
                                return reply_ok(id, Json::Array(Vec::new()));
                            };
                            match ch {
                                "\n" => {
                                    return reply_ok(id, worker_on_type_newline_json(doc, line));
                                }
                                "}" => {
                                    let path = doc.path.clone();
                                    let ver = doc.version.max(0) as u64;
                                    let end_pos = analysis::document_end_position(
                                        &doc.text,
                                        doc.position_encoding,
                                    );
                                    if let Some(worker) = self.worker.as_mut()
                                        && let Ok(resp) =
                                            worker.lsp_query("formatting", &path, 0, 0, Some(ver))
                                        && !worker.is_degraded()
                                        && resp.get("ok").and_then(Json::as_bool) == Some(true)
                                        && resp
                                            .get("diagnostics")
                                            .and_then(Json::as_array)
                                            .is_none_or(<[_]>::is_empty)
                                    {
                                        return reply_ok(
                                            id,
                                            worker_formatting_edits_to_lsp(end_pos, &resp)
                                                .unwrap_or_else(|| Json::Array(Vec::new())),
                                        );
                                    }
                                    return reply_ok(id, Json::Array(Vec::new()));
                                }
                                _ => return reply_ok(id, Json::Array(Vec::new())),
                            }
                        }
                        self.docs
                            .get(u)
                            .map(|d| analysis::on_type_formatting_json(d, line, col, ch))
                            .unwrap_or_else(|| Json::Array(Vec::new()))
                    }
                    _ => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/codeAction" => {
                let range = params
                    .and_then(|p| p.get("range"))
                    .and_then(|r| parse_range(Some(r)));
                let (sl, el) = match range {
                    Some((sl, _, el, _)) => (
                        u32::try_from(sl).unwrap_or(0),
                        u32::try_from(el).unwrap_or(0),
                    ),
                    None => (0, u32::MAX),
                };
                let only: Vec<&str> = params
                    .and_then(|p| p.get("context"))
                    .and_then(|c| c.get("only"))
                    .and_then(Json::as_array)
                    .map(|arr| {
                        arr.iter()
                            .take(analysis::MAX_CODE_ACTION_KINDS)
                            .filter_map(Json::as_str)
                            .collect()
                    })
                    .unwrap_or_default();
                let allow_quickfix = only.is_empty() || only.contains(&"quickfix");
                let res = match extract_uri(params) {
                    Some(u) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = if allow_quickfix {
                            match (doc_info, self.worker.as_mut()) {
                                (Some((path, ver)), Some(worker)) => {
                                    if worker.is_degraded() {
                                        Some(Json::Array(Vec::new()))
                                    } else {
                                        match worker.lsp_query(
                                            "code_actions",
                                            &path,
                                            sl,
                                            0,
                                            Some(ver),
                                        ) {
                                            Ok(_) if worker.is_degraded() => {
                                                Some(Json::Array(Vec::new()))
                                            }
                                            Ok(resp)
                                                if resp.get("ok").and_then(Json::as_bool)
                                                    == Some(true) =>
                                            {
                                                worker_code_actions_to_lsp(u, sl, el, &resp)
                                            }
                                            _ => None,
                                        }
                                    }
                                }
                                _ => None,
                            }
                        } else {
                            None
                        };
                        match worker_res {
                            Some(val) => val,
                            None => self
                                .docs
                                .get(u)
                                .map(|d| analysis::code_actions_with_only_json(d, sl, el, &only))
                                .unwrap_or_else(|| Json::Array(Vec::new())),
                        }
                    }
                    None => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "codeAction/resolve" => {
                if self.worker.is_some() {
                    let Some(action) = params else {
                        return reply_ok(id, Json::Null);
                    };
                    let Json::Object(mut map) = action.clone() else {
                        return reply_ok(id, action.clone());
                    };
                    let uri = map
                        .get("data")
                        .and_then(|d| d.get("uri"))
                        .and_then(Json::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_WORKER_RESOLVE_URI_BYTES)
                        .map(str::to_owned);
                    let is_organize = map.get("kind").and_then(Json::as_str)
                        == Some("source.organizeImports")
                        || map
                            .get("data")
                            .and_then(|d| d.get("kind"))
                            .and_then(Json::as_str)
                            == Some("source.organizeImports");
                    let doc_info = uri.as_deref().and_then(|u| {
                        self.docs
                            .get(u)
                            .map(|d| (u.to_owned(), d.path.clone(), d.version.max(0) as u64))
                    });
                    if let (Some((u, path, ver)), Some(worker)) = (doc_info, self.worker.as_mut())
                        && !worker.is_degraded()
                    {
                        if is_organize {
                            if let Ok(resp) =
                                worker.lsp_query("organize_imports", &path, 0, 0, Some(ver))
                                && !worker.is_degraded()
                                && resp.get("ok").and_then(Json::as_bool) == Some(true)
                                && let Some(edit) = worker_organize_imports_edit_to_lsp(&resp)
                            {
                                let mut changes = BTreeMap::new();
                                changes.insert(u, Json::Array(vec![edit]));
                                map.insert(
                                    "edit".to_owned(),
                                    Json::obj([("changes", Json::Object(changes))]),
                                );
                            }
                        } else if !map.contains_key("edit")
                            && let Some(title) = map
                                .get("title")
                                .and_then(Json::as_str)
                                .filter(|s| s.len() <= MAX_WORKER_RESOLVE_URI_BYTES)
                        {
                            let want_title = sanitize_worker_text(title);
                            if let Ok(resp) =
                                worker.lsp_query("code_actions", &path, 0, 0, Some(ver))
                                && !worker.is_degraded()
                                && resp.get("ok").and_then(Json::as_bool) == Some(true)
                                && let Some(Json::Array(actions)) = worker_code_actions_to_lsp(
                                    &u,
                                    0,
                                    u32::MAX.saturating_sub(1),
                                    &resp,
                                )
                                && let Some(found) = actions.into_iter().find(|a| {
                                    a.get("title").and_then(Json::as_str)
                                        == Some(want_title.as_str())
                                })
                                && let Some(edit) = found.get("edit")
                            {
                                map.insert("edit".to_owned(), edit.clone());
                            }
                        }
                    }
                    return reply_ok(id, Json::Object(map));
                }
                let scope = self.workspace_scope();
                let res = params
                    .map(|p| analysis::resolve_code_action_in_scope_json(p, scope))
                    .unwrap_or(Json::Null);
                reply_ok(id, res)
            }
            "workspace/executeCommand" => {
                let cmd = params.and_then(|p| p.get("command")).and_then(Json::as_str);
                let arg_uri = params
                    .and_then(|p| p.get("arguments"))
                    .and_then(Json::as_array)
                    .and_then(|arr| arr.iter().take(MAX_EXECUTE_COMMAND_ARGS).next())
                    .and_then(|arg| {
                        arg.as_str()
                            .or_else(|| arg.get("uri").and_then(Json::as_str))
                    })
                    .filter(|s| is_valid_lsp_uri(s));
                match cmd {
                    Some("sn-lsp.organizeImports") => {
                        if self.worker.is_some() {
                            let doc_info = arg_uri.and_then(|u| {
                                self.docs.get(u).map(|d| {
                                    (u.to_owned(), d.path.clone(), d.version.max(0) as u64)
                                })
                            });
                            if let (Some((u, path, ver)), Some(worker)) =
                                (doc_info, self.worker.as_mut())
                            {
                                if worker.is_degraded() {
                                    return reply_ok(id, Json::Null);
                                }
                                if let Ok(resp) =
                                    worker.lsp_query("organize_imports", &path, 0, 0, Some(ver))
                                    && !worker.is_degraded()
                                    && resp.get("ok").and_then(Json::as_bool) == Some(true)
                                    && let Some(edit) = worker_organize_imports_edit_to_lsp(&resp)
                                {
                                    let mut changes = BTreeMap::new();
                                    changes.insert(u, Json::Array(vec![edit]));
                                    return reply_ok(
                                        id,
                                        Json::obj([("changes", Json::Object(changes))]),
                                    );
                                }
                            }
                            return reply_ok(id, Json::Null);
                        }
                        let res = arg_uri
                            .and_then(|u| self.docs.get(u).map(|d| (u, d)))
                            .and_then(|(u, doc)| {
                                let edit = analysis::organize_imports_edit_json(doc)?;
                                let mut changes = BTreeMap::new();
                                changes.insert(u.to_owned(), Json::Array(vec![edit]));
                                Some(Json::obj([("changes", Json::Object(changes))]))
                            })
                            .unwrap_or(Json::Null);
                        reply_ok(id, res)
                    }
                    Some("sn-lsp.formatDocument") => {
                        if self.worker.is_some() {
                            let doc_info = arg_uri.and_then(|u| {
                                self.docs.get(u).map(|d| {
                                    (
                                        u.to_owned(),
                                        d.path.clone(),
                                        d.version.max(0) as u64,
                                        analysis::document_end_position(
                                            &d.text,
                                            d.position_encoding,
                                        ),
                                    )
                                })
                            });
                            if let (Some((u, path, ver, end_pos)), Some(worker)) =
                                (doc_info, self.worker.as_mut())
                            {
                                if worker.is_degraded() {
                                    return reply_ok(id, Json::Null);
                                }
                                if let Ok(resp) =
                                    worker.lsp_query("formatting", &path, 0, 0, Some(ver))
                                    && !worker.is_degraded()
                                    && resp.get("ok").and_then(Json::as_bool) == Some(true)
                                    && let Some(Json::Array(edits)) =
                                        worker_formatting_edits_to_lsp(end_pos, &resp)
                                    && !edits.is_empty()
                                {
                                    let mut changes = BTreeMap::new();
                                    changes.insert(u, Json::Array(edits));
                                    return reply_ok(
                                        id,
                                        Json::obj([("changes", Json::Object(changes))]),
                                    );
                                }
                            }
                            return reply_ok(id, Json::Null);
                        }
                        let res = arg_uri
                            .and_then(|u| self.docs.get(u).map(|d| (u, d)))
                            .and_then(|(u, doc)| match analysis::formatting_json(doc) {
                                Json::Array(edits) if !edits.is_empty() => {
                                    let mut changes = BTreeMap::new();
                                    changes.insert(u.to_owned(), Json::Array(edits));
                                    Some(Json::obj([("changes", Json::Object(changes))]))
                                }
                                _ => None,
                            })
                            .unwrap_or(Json::Null);
                        reply_ok(id, res)
                    }
                    Some("sn-lsp.graphSummary") => {
                        if self.worker.is_some() {
                            let doc_info = arg_uri.and_then(|u| {
                                self.docs
                                    .get(u)
                                    .map(|d| (d.path.clone(), d.version.max(0) as u64))
                            });
                            if let (Some((path, ver)), Some(worker)) =
                                (doc_info, self.worker.as_mut())
                                && !worker.is_degraded()
                                && let Ok(resp) =
                                    worker.lsp_query("graph_summary", &path, 0, 0, Some(ver))
                                && !worker.is_degraded()
                                && resp.get("ok").and_then(Json::as_bool) == Some(true)
                                && let Some(summary) = worker_graph_summary_to_lsp(&resp)
                            {
                                return reply_ok(id, summary);
                            }
                            return reply_ok(id, Json::Null);
                        }
                        #[cfg(feature = "in-process-oracle")]
                        let res = arg_uri
                            .and_then(|u| self.docs.get(u))
                            .map(|doc| {
                                let rel_path = self.graph_summary_rel_path(&doc.path);
                                match srx_sn::graph::index_source_to_graph(&rel_path, &doc.text) {
                                    Ok(shard) => Json::obj([
                                        ("root_blake3", Json::s(&shard.root_blake3)),
                                        ("node_count", Json::Number(shard.nodes.len() as i64)),
                                        (
                                            "wit_contract",
                                            Json::s(srx_sn::wasm::SHARBH_CORE_WIT_CONTRACT),
                                        ),
                                    ]),
                                    Err(err) => Json::obj([(
                                        "error",
                                        Json::s(sanitize_graph_summary_error(&err)),
                                    )]),
                                }
                            })
                            .unwrap_or(Json::Null);
                        #[cfg(not(feature = "in-process-oracle"))]
                        let res = Json::Null;
                        reply_ok(id, res)
                    }
                    Some(other) => match id {
                        Some(req_id) => vec![error_response(
                            req_id,
                            -32602,
                            &format!("Unknown command: {}", sanitize_error_token(other)),
                        )],
                        None => Vec::new(),
                    },
                    None => match id {
                        Some(req_id) => vec![error_response(req_id, -32602, "Missing command")],
                        None => Vec::new(),
                    },
                }
            }
            "textDocument/completion" => {
                let pos = extract_pos(params);
                let res = match extract_uri(params) {
                    Some(u) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let (line, col) = pos.unwrap_or((0, 0));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Array(Vec::new()))
                                } else {
                                    match worker.lsp_query(
                                        "completion",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => {
                                            Some(Json::Array(Vec::new()))
                                        }
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            Some(worker_completion_to_lsp(u, &resp))
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => {
                                let scope = self.workspace_scope();
                                self.docs
                                    .get(u)
                                    .map(|d| match pos {
                                        Some((l, c)) => {
                                            analysis::completion_in_scope_json(d, scope, l, c)
                                        }
                                        None => analysis::completion_json(d),
                                    })
                                    .unwrap_or_else(|| Json::Array(Vec::new()))
                            }
                        }
                    }
                    None => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "completionItem/resolve" => {
                if self.worker.is_some() {
                    let Some(item) = params else {
                        return reply_ok(id, Json::Null);
                    };
                    let Json::Object(mut map) = item.clone() else {
                        return reply_ok(id, item.clone());
                    };
                    let label = map
                        .get("label")
                        .and_then(Json::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_WORKER_RESOLVE_IDENT_BYTES)
                        .map(|s| s.strip_prefix('@').unwrap_or(s).to_owned());
                    let origin_uri = map
                        .get("data")
                        .and_then(|d| d.get("uri"))
                        .and_then(Json::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_WORKER_RESOLVE_URI_BYTES)
                        .map(str::to_owned);
                    let target = label.and_then(|bare| {
                        if let Some(ref u) = origin_uri
                            && let Some(d) = self.docs.get(u)
                            && let Some((line0, col0)) = worker_find_ident_position(&d.text, &bare)
                        {
                            return Some((d.path.clone(), d.version.max(0) as u64, line0, col0));
                        }
                        for d in self.docs.values().take(MAX_WORKER_ITEMS) {
                            if let Some((line0, col0)) = worker_find_ident_position(&d.text, &bare)
                            {
                                return Some((
                                    d.path.clone(),
                                    d.version.max(0) as u64,
                                    line0,
                                    col0,
                                ));
                            }
                        }
                        None
                    });
                    if let (Some((path, ver, line0, col0)), Some(worker)) =
                        (target, self.worker.as_mut())
                        && !worker.is_degraded()
                        && let Ok(resp) = worker.lsp_query("hover", &path, line0, col0, Some(ver))
                        && !worker.is_degraded()
                        && resp.get("ok").and_then(Json::as_bool) == Some(true)
                        && let Some(md) = resp
                            .get("payload")
                            .and_then(|p| p.get("contents"))
                            .and_then(Json::as_str)
                            .map(sanitize_worker_text)
                            .filter(|s| !s.is_empty())
                    {
                        map.insert(
                            "documentation".to_owned(),
                            Json::obj([("kind", Json::s("markdown")), ("value", Json::s(md))]),
                        );
                    }
                    return reply_ok(id, Json::Object(map));
                }
                let scope = self.workspace_scope();
                let res = params
                    .map(|item| analysis::resolve_completion_item_in_scope_json(item, scope))
                    .unwrap_or(Json::Null);
                reply_ok(id, res)
            }
            "textDocument/semanticTokens/full" => {
                let res = match extract_uri(params).and_then(|u| self.docs.get(u).map(|d| (u, d))) {
                    Some((u, doc)) => {
                        let path = doc.path.clone();
                        let ver = doc.version.max(0) as u64;
                        let result_id = self.semantic_token_result_id(u, doc);
                        if let Some(worker) = self.worker.as_mut() {
                            if worker.is_degraded() {
                                return reply_ok(
                                    id,
                                    Json::obj([("data", Json::Array(Vec::new()))]),
                                );
                            }
                            match worker.lsp_query("semantic_tokens", &path, 0, 0, Some(ver)) {
                                Ok(_) if worker.is_degraded() => {
                                    return reply_ok(
                                        id,
                                        Json::obj([("data", Json::Array(Vec::new()))]),
                                    );
                                }
                                Ok(resp)
                                    if resp.get("ok").and_then(Json::as_bool) == Some(true) =>
                                {
                                    if let Some(raw) = worker_semantic_tokens_raw(&resp) {
                                        let json =
                                            worker_semantic_tokens_full_json(&result_id, &raw);
                                        self.semantic_token_cache
                                            .insert(u.to_owned(), (result_id, raw));
                                        return reply_ok(id, json);
                                    }
                                }
                                _ => {}
                            }
                        }
                        let Some(doc) = self.docs.get(u) else {
                            return reply_ok(id, Json::obj([("data", Json::Array(Vec::new()))]));
                        };
                        let raw = analysis::semantic_tokens_raw(doc);
                        let json = analysis::semantic_tokens_full_with_id_json(&result_id, &raw);
                        self.semantic_token_cache
                            .insert(u.to_owned(), (result_id, raw));
                        json
                    }
                    None => Json::obj([("data", Json::Array(Vec::new()))]),
                };
                reply_ok(id, res)
            }
            "textDocument/semanticTokens/full/delta" => {
                let prev_id = params
                    .and_then(|p| p.get("previousResultId"))
                    .and_then(Json::as_str);
                let res = match extract_uri(params).and_then(|u| self.docs.get(u).map(|d| (u, d))) {
                    Some((u, doc)) => {
                        let path = doc.path.clone();
                        let ver = doc.version.max(0) as u64;
                        let result_id = self.semantic_token_result_id(u, doc);
                        if let Some(worker) = self.worker.as_mut() {
                            if worker.is_degraded() {
                                return reply_ok(
                                    id,
                                    Json::obj([("data", Json::Array(Vec::new()))]),
                                );
                            }
                            match worker.lsp_query("semantic_tokens", &path, 0, 0, Some(ver)) {
                                Ok(_) if worker.is_degraded() => {
                                    return reply_ok(
                                        id,
                                        Json::obj([("data", Json::Array(Vec::new()))]),
                                    );
                                }
                                Ok(resp)
                                    if resp.get("ok").and_then(Json::as_bool) == Some(true) =>
                                {
                                    if let Some(raw) = worker_semantic_tokens_raw(&resp) {
                                        let json = match (prev_id, self.semantic_token_cache.get(u))
                                        {
                                            (Some(pid), Some((cached_id, cached_raw)))
                                                if pid == cached_id =>
                                            {
                                                worker_semantic_tokens_delta_json(
                                                    &result_id, cached_raw, &raw,
                                                )
                                            }
                                            _ => worker_semantic_tokens_full_json(&result_id, &raw),
                                        };
                                        self.semantic_token_cache
                                            .insert(u.to_owned(), (result_id, raw));
                                        return reply_ok(id, json);
                                    }
                                }
                                _ => {}
                            }
                        }
                        let Some(doc) = self.docs.get(u) else {
                            return reply_ok(id, Json::obj([("data", Json::Array(Vec::new()))]));
                        };
                        let raw = analysis::semantic_tokens_raw(doc);
                        let json = match (prev_id, self.semantic_token_cache.get(u)) {
                            (Some(pid), Some((cached_id, cached_raw))) if pid == cached_id => {
                                analysis::semantic_tokens_delta_json(&result_id, cached_raw, &raw)
                            }
                            _ => analysis::semantic_tokens_full_with_id_json(&result_id, &raw),
                        };
                        self.semantic_token_cache
                            .insert(u.to_owned(), (result_id, raw));
                        json
                    }
                    None => Json::obj([("data", Json::Array(Vec::new()))]),
                };
                reply_ok(id, res)
            }
            "textDocument/semanticTokens/range" => {
                let range = params
                    .and_then(|p| p.get("range"))
                    .and_then(|r| parse_range(Some(r)));
                let res = match (extract_uri(params), range) {
                    (Some(u), Some((sl, sc, el, ec))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        if let (Some((path, ver)), Some(worker)) = (doc_info, self.worker.as_mut())
                        {
                            if worker.is_degraded() {
                                return reply_ok(
                                    id,
                                    Json::obj([("data", Json::Array(Vec::new()))]),
                                );
                            }
                            match worker.lsp_query("semantic_tokens", &path, 0, 0, Some(ver)) {
                                Ok(_) if worker.is_degraded() => {
                                    return reply_ok(
                                        id,
                                        Json::obj([("data", Json::Array(Vec::new()))]),
                                    );
                                }
                                Ok(resp)
                                    if resp.get("ok").and_then(Json::as_bool) == Some(true) =>
                                {
                                    if let Some(raw) = worker_semantic_tokens_raw(&resp) {
                                        return reply_ok(
                                            id,
                                            worker_semantic_tokens_range_json(&raw, sl, sc, el, ec),
                                        );
                                    }
                                }
                                _ => {}
                            }
                        }
                        self.docs
                            .get(u)
                            .map(|doc| analysis::semantic_tokens_range_json(doc, sl, sc, el, ec))
                            .unwrap_or_else(|| Json::obj([("data", Json::Array(Vec::new()))]))
                    }
                    _ => Json::obj([("data", Json::Array(Vec::new()))]),
                };
                reply_ok(id, res)
            }
            "textDocument/inlayHint" => {
                let range = params
                    .and_then(|p| p.get("range"))
                    .and_then(|r| parse_range(Some(r)));
                let (sl, el) = match range {
                    Some((sl, _, el, _)) => (sl, el),
                    None => (0, usize::MAX),
                };
                let res = match extract_uri(params) {
                    Some(u) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        if let (Some((path, ver)), Some(worker)) = (doc_info, self.worker.as_mut())
                        {
                            if worker.is_degraded() {
                                return reply_ok(id, Json::Array(Vec::new()));
                            }
                            match worker.lsp_query("inlay_hints", &path, 0, 0, Some(ver)) {
                                Ok(_) if worker.is_degraded() => {
                                    return reply_ok(id, Json::Array(Vec::new()));
                                }
                                Ok(resp)
                                    if resp.get("ok").and_then(Json::as_bool) == Some(true) =>
                                {
                                    return reply_ok(
                                        id,
                                        worker_inlay_hints_to_lsp(u, &resp, sl, el),
                                    );
                                }
                                _ => {}
                            }
                        }
                        self.docs
                            .get(u)
                            .map(|d| analysis::inlay_hints_json(d, sl, el))
                            .unwrap_or_else(|| Json::Array(Vec::new()))
                    }
                    None => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/typeDefinition" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Null)
                                } else {
                                    match worker.lsp_query(
                                        "type_def",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => Some(Json::Null),
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            resp.get("payload")
                                                .and_then(|p| p.get("location"))
                                                .and_then(|loc| worker_location_to_lsp(u, loc))
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => {
                                let scope = self.workspace_scope();
                                self.docs
                                    .get(u)
                                    .map(|d| {
                                        analysis::type_definition_in_scope_json(d, scope, line, col)
                                    })
                                    .unwrap_or(Json::Null)
                            }
                        }
                    }
                    _ => Json::Null,
                };
                reply_ok(id, res)
            }
            "textDocument/implementation" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Array(Vec::new()))
                                } else {
                                    match worker.lsp_query(
                                        "impl",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => {
                                            Some(Json::Array(Vec::new()))
                                        }
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            let locs: Vec<Json> = resp
                                                .get("payload")
                                                .and_then(|p| p.get("implementations"))
                                                .and_then(Json::as_array)
                                                .map(|arr| {
                                                    arr.iter()
                                                        .take(MAX_WORKER_ITEMS)
                                                        .filter_map(|e| {
                                                            worker_location_to_lsp(u, e)
                                                        })
                                                        .collect()
                                                })
                                                .unwrap_or_default();
                                            if locs.is_empty() {
                                                None
                                            } else {
                                                Some(Json::Array(locs))
                                            }
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => {
                                let scope = self.workspace_scope();
                                self.docs
                                    .get(u)
                                    .map(|d| {
                                        analysis::implementation_in_scope_json(d, scope, line, col)
                                    })
                                    .unwrap_or_else(|| Json::Array(Vec::new()))
                            }
                        }
                    }
                    _ => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/selectionRange" => {
                let positions: Vec<(usize, usize)> = params
                    .and_then(|p| p.get("positions"))
                    .and_then(Json::as_array)
                    .map(|arr| {
                        arr.iter()
                            .take(analysis::MAX_SELECTION_RANGE_POSITIONS)
                            .filter_map(|pos| {
                                let line = pos.get("line")?.as_i64()?;
                                let col = pos.get("character")?.as_i64()?;
                                if line < 0 || col < 0 {
                                    return None;
                                }
                                Some((usize::try_from(line).ok()?, usize::try_from(col).ok()?))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let res = match extract_uri(params) {
                    Some(u) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Json::Array(Vec::new())
                                } else {
                                    let mut items = Vec::with_capacity(positions.len());
                                    let mut degraded_hit = false;
                                    for &(line, col) in &positions {
                                        match worker.lsp_query(
                                            "selection_range",
                                            &path,
                                            line as u32,
                                            col as u32,
                                            Some(ver),
                                        ) {
                                            Ok(_) if worker.is_degraded() => {
                                                degraded_hit = true;
                                                break;
                                            }
                                            Ok(resp)
                                                if resp.get("ok").and_then(Json::as_bool)
                                                    == Some(true) =>
                                            {
                                                if let Some(chain) = worker_selection_chain(&resp) {
                                                    items.push(chain);
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                    if degraded_hit {
                                        Json::Array(Vec::new())
                                    } else if !items.is_empty() {
                                        Json::Array(items)
                                    } else {
                                        self.docs
                                            .get(u)
                                            .map(|d| analysis::selection_ranges_json(d, &positions))
                                            .unwrap_or_else(|| Json::Array(Vec::new()))
                                    }
                                }
                            }
                            _ => self
                                .docs
                                .get(u)
                                .map(|d| analysis::selection_ranges_json(d, &positions))
                                .unwrap_or_else(|| Json::Array(Vec::new())),
                        }
                    }
                    None => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/linkedEditingRange" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Null)
                                } else {
                                    match worker.lsp_query(
                                        "linked_editing",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => Some(Json::Null),
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            Some(
                                                worker_linked_editing_to_lsp(&resp)
                                                    .unwrap_or(Json::Null),
                                            )
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => self
                                .docs
                                .get(u)
                                .map(|d| analysis::linked_editing_ranges_json(d, line, col))
                                .unwrap_or(Json::Null),
                        }
                    }
                    _ => Json::Null,
                };
                reply_ok(id, res)
            }
            "textDocument/diagnostic" => {
                let prev_id = params
                    .and_then(|p| p.get("previousResultId"))
                    .and_then(Json::as_str);
                let doc_snap = extract_uri(params).and_then(|u| {
                    self.docs.get(u).map(|d| {
                        let result_id = self.diagnostic_result_id(u, d);
                        (
                            u.to_owned(),
                            d.path.clone(),
                            d.version.max(0) as u64,
                            result_id,
                        )
                    })
                });
                let res = match doc_snap {
                    Some((u, path, ver, result_id)) => {
                        if prev_id == Some(result_id.as_str()) {
                            Json::obj([
                                ("kind", Json::s("unchanged")),
                                ("resultId", Json::s(result_id)),
                            ])
                        } else {
                            let items = self
                                .pull_worker_diagnostics(&path, ver)
                                .or_else(|| self.docs.get(&u).map(analysis::diagnostics_json))
                                .unwrap_or_else(|| Json::Array(Vec::new()));
                            Json::obj([
                                ("kind", Json::s("full")),
                                ("resultId", Json::s(result_id)),
                                ("items", items),
                            ])
                        }
                    }
                    None => Json::obj([
                        ("kind", Json::s("full")),
                        ("items", Json::Array(Vec::new())),
                    ]),
                };
                reply_ok(id, res)
            }
            "workspace/diagnostic" => {
                let mut prev_ids: BTreeMap<&str, &str> = BTreeMap::new();
                if let Some(arr) = params
                    .and_then(|p| p.get("previousResultIds"))
                    .and_then(Json::as_array)
                {
                    for entry in arr.iter().take(MAX_WORKSPACE_DIAGNOSTIC_PREVIOUS_IDS) {
                        if let (Some(uri), Some(val)) = (
                            entry.get("uri").and_then(Json::as_str),
                            entry.get("value").and_then(Json::as_str),
                        ) {
                            prev_ids.insert(uri, val);
                        }
                    }
                }
                let snaps: Vec<(String, String, i64, String)> = self
                    .docs
                    .iter()
                    .map(|(uri, doc)| {
                        let result_id = self.diagnostic_result_id(uri, doc);
                        (uri.clone(), doc.path.clone(), doc.version, result_id)
                    })
                    .collect();
                let mut reports = Vec::with_capacity(snaps.len());
                for (uri, path, version, result_id) in snaps {
                    if prev_ids.get(uri.as_str()).copied() == Some(result_id.as_str()) {
                        reports.push(Json::obj([
                            ("uri", Json::s(uri)),
                            ("version", Json::Number(version)),
                            ("kind", Json::s("unchanged")),
                            ("resultId", Json::s(result_id)),
                        ]));
                    } else {
                        let items = self
                            .pull_worker_diagnostics(&path, version.max(0) as u64)
                            .or_else(|| self.docs.get(&uri).map(analysis::diagnostics_json))
                            .unwrap_or_else(|| Json::Array(Vec::new()));
                        reports.push(Json::obj([
                            ("uri", Json::s(uri)),
                            ("version", Json::Number(version)),
                            ("kind", Json::s("full")),
                            ("resultId", Json::s(result_id)),
                            ("items", items),
                        ]));
                    }
                }
                reply_ok(id, Json::obj([("items", Json::Array(reports))]))
            }
            "workspace/didChangeConfiguration" => {
                let settings = params.and_then(|p| p.get("settings"));
                let cfg = settings.and_then(|s| s.get("shulni")).or(settings);
                let mut new_profile = self.profile;
                let mut new_depot = self.depot_dir.clone();
                if let Some(cfg_obj) = cfg {
                    if let Some(prof_str) = cfg_obj.get("profile").and_then(Json::as_str) {
                        match prof_str {
                            "rp2350" | "mcu" | "McuStaticVault" | "McuRp2350" => {
                                new_profile = LspProfile::McuStaticVault;
                            }
                            "host" | "HostOsSlab" => {
                                new_profile = LspProfile::HostOsSlab;
                            }
                            _ => {}
                        }
                    }
                    if let Some(depot_val) =
                        cfg_obj.get("depotDir").or_else(|| cfg_obj.get("depot"))
                    {
                        match depot_val {
                            Json::Str(s) => {
                                if s.is_empty() {
                                    new_depot = None;
                                } else if is_valid_config_path(s) {
                                    new_depot = Some(PathBuf::from(s));
                                }
                            }
                            Json::Null => {
                                new_depot = None;
                            }
                            _ => {}
                        }
                    }
                }
                if new_profile == self.profile && new_depot == self.depot_dir {
                    return Vec::new();
                }
                self.profile = new_profile;
                self.depot_dir = new_depot;
                self.watched_generation = self.watched_generation.saturating_add(1);
                let to_refresh: Vec<(String, i64, String)> = self
                    .docs
                    .iter()
                    .map(|(u, d)| (u.clone(), d.version, d.text.clone()))
                    .collect();
                let overlays = self.open_overlays();
                let mut out = Vec::with_capacity(to_refresh.len());
                for (u, version, text) in to_refresh {
                    let state = self.analyze_with_overlays(&u, version, text, &overlays);
                    out.push(publish_diagnostics(
                        &u,
                        Some(version),
                        analysis::diagnostics_json(&state),
                    ));
                    self.docs.insert(u, state);
                }
                out
            }
            "workspace/didChangeWorkspaceFolders" => {
                let Some(event) = params.and_then(|p| p.get("event")) else {
                    return Vec::new();
                };
                let mut next_folders = self.workspace_folders.clone();
                if let Some(removed) = event.get("removed").and_then(Json::as_array) {
                    let mut remove_norm: BTreeSet<PathBuf> = BTreeSet::new();
                    for f in removed.iter().take(MAX_WORKSPACE_FOLDERS) {
                        let Some(uri) = f
                            .get("uri")
                            .and_then(Json::as_str)
                            .filter(|s| is_valid_lsp_uri(s))
                        else {
                            continue;
                        };
                        let raw_path = analysis::uri_to_path(uri);
                        if !raw_path.is_empty() {
                            remove_norm.insert(workspace::normalize_path(Path::new(&raw_path)));
                        }
                    }
                    if !remove_norm.is_empty() {
                        next_folders
                            .retain(|p| !remove_norm.contains(&workspace::normalize_path(p)));
                    }
                }
                if let Some(added) = event.get("added").and_then(Json::as_array) {
                    for f in added.iter().take(MAX_WORKSPACE_FOLDERS) {
                        if next_folders.len() >= MAX_WORKSPACE_FOLDERS {
                            break;
                        }
                        let Some(uri) = f
                            .get("uri")
                            .and_then(Json::as_str)
                            .filter(|s| is_valid_lsp_uri(s))
                        else {
                            continue;
                        };
                        let raw_path = analysis::uri_to_path(uri);
                        if raw_path.is_empty() {
                            continue;
                        }
                        let path = PathBuf::from(raw_path);
                        let norm = workspace::normalize_path(&path);
                        if !next_folders
                            .iter()
                            .any(|existing| workspace::normalize_path(existing) == norm)
                        {
                            next_folders.push(path);
                        }
                    }
                }
                let next_root = next_folders.first().cloned();
                if next_folders == self.workspace_folders && next_root == self.workspace_root {
                    return Vec::new();
                }
                self.workspace_folders = next_folders;
                self.workspace_root = next_root;
                self.watched_generation = self.watched_generation.saturating_add(1);
                let to_refresh: Vec<(String, i64, String)> = self
                    .docs
                    .iter()
                    .map(|(u, d)| (u.clone(), d.version, d.text.clone()))
                    .collect();
                let overlays = self.open_overlays();
                let mut out = Vec::with_capacity(to_refresh.len());
                for (u, version, text) in to_refresh {
                    let state = self.analyze_with_overlays(&u, version, text, &overlays);
                    out.push(publish_diagnostics(
                        &u,
                        Some(version),
                        analysis::diagnostics_json(&state),
                    ));
                    self.docs.insert(u, state);
                }
                out
            }
            "workspace/didChangeWatchedFiles" => {
                let mut changed_paths: BTreeSet<PathBuf> = BTreeSet::new();
                let mut affected_manifests: BTreeSet<PathBuf> = BTreeSet::new();
                let mut any_manifest_changed = false;
                if let Some(changes) = params
                    .and_then(|p| p.get("changes"))
                    .and_then(Json::as_array)
                {
                    for ev in changes.iter().take(MAX_WATCHED_FILE_CHANGES) {
                        if let Some(uri) = ev.get("uri").and_then(Json::as_str) {
                            record_affected_uri(
                                uri,
                                &mut changed_paths,
                                &mut affected_manifests,
                                &mut any_manifest_changed,
                            );
                        }
                    }
                }
                if changed_paths.is_empty() {
                    return Vec::new();
                }
                self.watched_generation = self.watched_generation.saturating_add(1);
                let empty_skip = BTreeSet::new();
                self.refresh_affected_open_docs(
                    &changed_paths,
                    &affected_manifests,
                    any_manifest_changed,
                    &empty_skip,
                )
            }
            "workspace/didCreateFiles" => {
                let mut changed_paths: BTreeSet<PathBuf> = BTreeSet::new();
                let mut affected_manifests: BTreeSet<PathBuf> = BTreeSet::new();
                let mut any_manifest_changed = false;
                if let Some(files) = params.and_then(|p| p.get("files")).and_then(Json::as_array) {
                    for entry in files.iter().take(MAX_FILE_OPERATIONS) {
                        if let Some(uri) = entry.get("uri").and_then(Json::as_str) {
                            record_affected_uri(
                                uri,
                                &mut changed_paths,
                                &mut affected_manifests,
                                &mut any_manifest_changed,
                            );
                        }
                    }
                }
                if changed_paths.is_empty() {
                    return Vec::new();
                }
                self.watched_generation = self.watched_generation.saturating_add(1);
                let empty_skip = BTreeSet::new();
                self.refresh_affected_open_docs(
                    &changed_paths,
                    &affected_manifests,
                    any_manifest_changed,
                    &empty_skip,
                )
            }
            "workspace/didDeleteFiles" => {
                let mut changed_paths: BTreeSet<PathBuf> = BTreeSet::new();
                let mut affected_manifests: BTreeSet<PathBuf> = BTreeSet::new();
                let mut any_manifest_changed = false;
                let mut out = Vec::new();
                if let Some(files) = params.and_then(|p| p.get("files")).and_then(Json::as_array) {
                    for entry in files.iter().take(MAX_FILE_OPERATIONS) {
                        let Some(uri) = entry.get("uri").and_then(Json::as_str) else {
                            continue;
                        };
                        if !record_affected_uri(
                            uri,
                            &mut changed_paths,
                            &mut affected_manifests,
                            &mut any_manifest_changed,
                        ) {
                            continue;
                        }
                        if analysis::uri_to_path(uri).ends_with(".sn")
                            && let Some((closed_uri, _)) = self.remove_open_doc_by_uri_or_norm(uri)
                        {
                            out.push(publish_diagnostics(
                                &closed_uri,
                                None,
                                Json::Array(Vec::new()),
                            ));
                        }
                    }
                }
                if changed_paths.is_empty() && out.is_empty() {
                    return Vec::new();
                }
                self.watched_generation = self.watched_generation.saturating_add(1);
                let empty_skip = BTreeSet::new();
                out.extend(self.refresh_affected_open_docs(
                    &changed_paths,
                    &affected_manifests,
                    any_manifest_changed,
                    &empty_skip,
                ));
                out
            }
            "workspace/didRenameFiles" => {
                let mut changed_paths: BTreeSet<PathBuf> = BTreeSet::new();
                let mut affected_manifests: BTreeSet<PathBuf> = BTreeSet::new();
                let mut any_manifest_changed = false;
                let mut moved_docs: Vec<(String, i64, String)> = Vec::new();
                let mut out = Vec::new();
                if let Some(files) = params.and_then(|p| p.get("files")).and_then(Json::as_array) {
                    for entry in files.iter().take(MAX_FILE_OPERATIONS) {
                        let (Some(old_uri), Some(new_uri)) = (
                            entry.get("oldUri").and_then(Json::as_str),
                            entry.get("newUri").and_then(Json::as_str),
                        ) else {
                            continue;
                        };
                        if !is_valid_lsp_uri(old_uri) || !is_valid_lsp_uri(new_uri) {
                            continue;
                        }
                        let old_norm =
                            workspace::normalize_path(Path::new(&analysis::uri_to_path(old_uri)));
                        let new_norm =
                            workspace::normalize_path(Path::new(&analysis::uri_to_path(new_uri)));
                        if old_uri == new_uri || old_norm == new_norm {
                            continue;
                        }
                        let old_hit = record_affected_uri(
                            old_uri,
                            &mut changed_paths,
                            &mut affected_manifests,
                            &mut any_manifest_changed,
                        );
                        let new_hit = record_affected_uri(
                            new_uri,
                            &mut changed_paths,
                            &mut affected_manifests,
                            &mut any_manifest_changed,
                        );
                        if !old_hit && !new_hit {
                            continue;
                        }
                        let moved_idx = moved_docs.iter().position(|(u, _, _)| {
                            u == old_uri
                                || workspace::normalize_path(Path::new(&analysis::uri_to_path(u)))
                                    == old_norm
                        });
                        let moved_entry = if let Some(idx) = moved_idx {
                            let (_, ver, text) = moved_docs.remove(idx);
                            Some((ver, text))
                        } else if let Some((closed_uri, old_doc)) =
                            self.remove_open_doc_by_uri_or_norm(old_uri)
                        {
                            out.push(publish_diagnostics(
                                &closed_uri,
                                None,
                                Json::Array(Vec::new()),
                            ));
                            Some((old_doc.version, old_doc.text))
                        } else {
                            None
                        };
                        if let Some((ver, text)) = moved_entry
                            && analysis::uri_to_path(new_uri).ends_with(".sn")
                        {
                            // Overwrite any previously open or queued buffer at `new_uri`.
                            if let Some(prev_idx) = moved_docs.iter().position(|(u, _, _)| {
                                u == new_uri
                                    || workspace::normalize_path(Path::new(&analysis::uri_to_path(
                                        u,
                                    ))) == new_norm
                            }) {
                                moved_docs.remove(prev_idx);
                            }
                            if let Some((replaced_uri, _)) =
                                self.remove_open_doc_by_uri_or_norm(new_uri)
                                && replaced_uri != new_uri
                            {
                                out.push(publish_diagnostics(
                                    &replaced_uri,
                                    None,
                                    Json::Array(Vec::new()),
                                ));
                            }
                            if self.docs.len() + moved_docs.len() < MAX_OPEN_DOCUMENTS {
                                moved_docs.push((new_uri.to_owned(), ver, text));
                            }
                        }
                    }
                }
                if changed_paths.is_empty() && out.is_empty() {
                    return Vec::new();
                }
                let mut skip_uris = BTreeSet::new();
                if !moved_docs.is_empty() {
                    let mut overlays = self.open_overlays();
                    for (new_uri, _, text) in &moved_docs {
                        let new_path =
                            workspace::normalize_path(Path::new(&analysis::uri_to_path(new_uri)));
                        overlays.insert(new_path, text.clone());
                    }
                    for (new_uri, version, text) in moved_docs {
                        let state = self.analyze_with_overlays(&new_uri, version, text, &overlays);
                        out.push(publish_diagnostics(
                            &new_uri,
                            Some(version),
                            analysis::diagnostics_json(&state),
                        ));
                        self.docs.insert(new_uri.clone(), state);
                        skip_uris.insert(new_uri);
                    }
                }
                self.watched_generation = self.watched_generation.saturating_add(1);
                out.extend(self.refresh_affected_open_docs(
                    &changed_paths,
                    &affected_manifests,
                    any_manifest_changed,
                    &skip_uris,
                ));
                out
            }
            "workspace/willRenameFiles" => {
                let mut pairs: Vec<(String, String)> = Vec::new();
                if let Some(files) = params.and_then(|p| p.get("files")).and_then(Json::as_array) {
                    for entry in files.iter().take(MAX_FILE_OPERATIONS) {
                        let (Some(old_uri), Some(new_uri)) = (
                            entry.get("oldUri").and_then(Json::as_str),
                            entry.get("newUri").and_then(Json::as_str),
                        ) else {
                            continue;
                        };
                        if is_valid_lsp_uri(old_uri) && is_valid_lsp_uri(new_uri) {
                            pairs.push((old_uri.to_owned(), new_uri.to_owned()));
                        }
                    }
                }
                if self.worker.is_some() {
                    let valid_renames: Vec<(PathBuf, String, String)> = pairs
                        .iter()
                        .filter_map(|(old_uri, new_uri)| {
                            let old_raw = analysis::uri_to_path(old_uri);
                            let new_raw = analysis::uri_to_path(new_uri);
                            if !old_raw.ends_with(".sn") || !new_raw.ends_with(".sn") {
                                return None;
                            }
                            let old_path = workspace::normalize_path(Path::new(&old_raw));
                            let new_path = workspace::normalize_path(Path::new(&new_raw));
                            let old_stem = old_path.file_stem()?.to_str()?.to_owned();
                            let new_stem = new_path.file_stem()?.to_str()?.to_owned();
                            if old_stem == new_stem
                                || !is_valid_worker_rename_ident(&old_stem)
                                || !is_valid_worker_rename_ident(&new_stem)
                            {
                                return None;
                            }
                            Some((old_path, old_stem, new_stem))
                        })
                        .collect();
                    if valid_renames.is_empty()
                        || self
                            .worker
                            .as_ref()
                            .is_some_and(WorkerSupervisor::is_degraded)
                    {
                        return reply_ok(id, Json::Null);
                    }
                    let docs_info: Vec<(String, String, u64)> = self
                        .docs
                        .iter()
                        .take(MAX_WORKER_ITEMS)
                        .map(|(u, d)| (u.clone(), d.path.clone(), d.version.max(0) as u64))
                        .collect();
                    let mut doc_links_map: BTreeMap<String, Vec<(String, usize)>> = BTreeMap::new();
                    if let Some(worker) = self.worker.as_mut() {
                        for (uri, path, ver) in &docs_info {
                            if let Ok(resp) =
                                worker.lsp_query("document_links", path, 0, 0, Some(*ver))
                            {
                                if worker.is_degraded() {
                                    return reply_ok(id, Json::Null);
                                }
                                if resp.get("ok").and_then(Json::as_bool) == Some(true)
                                    && let Some(links) = resp
                                        .get("payload")
                                        .and_then(|p| p.get("links"))
                                        .and_then(Json::as_array)
                                {
                                    let parsed = links
                                        .iter()
                                        .take(MAX_WORKER_ITEMS)
                                        .filter_map(|l| {
                                            let m = l.get("module").and_then(Json::as_str).filter(
                                                |s| {
                                                    !s.is_empty()
                                                        && s.len() <= MAX_WORKER_RESOLVE_URI_BYTES
                                                },
                                            )?;
                                            let ln1 = l.get("line").and_then(Json::as_i64)?;
                                            if ln1 < 1 {
                                                return None;
                                            }
                                            Some((m.to_owned(), usize::try_from(ln1 - 1).ok()?))
                                        })
                                        .collect();
                                    doc_links_map.insert(uri.clone(), parsed);
                                }
                            }
                        }
                    }
                    let mut changes: BTreeMap<String, Json> = BTreeMap::new();
                    let mut total_edits = 0usize;
                    for (uri, doc) in self.docs.iter().take(MAX_WORKER_ITEMS) {
                        if total_edits >= MAX_WORKER_ITEMS {
                            break;
                        }
                        let file_path = workspace::normalize_path(Path::new(&doc.path));
                        let file_manifest = workspace::find_package_manifest(&file_path)
                            .map(|m| workspace::normalize_path(&m));
                        let mut seen_spans: BTreeSet<(usize, usize)> = BTreeSet::new();
                        let mut file_edits: Vec<(usize, Json)> = Vec::new();
                        let line_starts: Vec<usize> = std::iter::once(0usize)
                            .chain(doc.text.match_indices('\n').map(|(i, _)| i + 1))
                            .collect();
                        let lines: Vec<&str> = doc.text.split('\n').collect();
                        let index =
                            crate::text_pos::LineIndex::new(&doc.text, doc.position_encoding);
                        for (old_norm, old_stem, new_stem) in &valid_renames {
                            let mut has_matching_use = false;
                            if let Some(links) = doc_links_map.get(uri) {
                                for (module, line0) in links {
                                    let segs: Vec<&str> = module.split("::").collect();
                                    if !worker_path_matches_module_segments(old_norm, &segs) {
                                        continue;
                                    }
                                    has_matching_use = true;
                                    let (Some(&line_start), Some(&raw_line)) =
                                        (line_starts.get(*line0), lines.get(*line0))
                                    else {
                                        continue;
                                    };
                                    let Some(rel_joined) = raw_line.find(module.as_str()) else {
                                        continue;
                                    };
                                    let prefix_bytes: usize = segs[..segs.len() - 2]
                                        .iter()
                                        .map(|s| s.len().saturating_add(2))
                                        .sum();
                                    let col_start = rel_joined.saturating_add(prefix_bytes);
                                    let col_end = col_start.saturating_add(old_stem.len());
                                    if raw_line.get(col_start..col_end) == Some(old_stem.as_str())
                                        && seen_spans.insert((
                                            line_start.saturating_add(col_start),
                                            line_start.saturating_add(col_end),
                                        ))
                                    {
                                        let sc = index.column(*line0, col_start);
                                        let ec = index.column(*line0, col_end);
                                        let Some(line_u32) = u32::try_from(*line0).ok() else {
                                            continue;
                                        };
                                        file_edits.push((
                                            line_start.saturating_add(col_start),
                                            Json::obj([
                                                (
                                                    "range",
                                                    lsp_point_range(
                                                        i64::from(line_u32),
                                                        i64::from(sc),
                                                        i64::from(line_u32),
                                                        i64::from(ec),
                                                    ),
                                                ),
                                                ("newText", Json::s(new_stem.clone())),
                                            ]),
                                        ));
                                    }
                                }
                            }
                            let same_dir = file_path.parent().is_some()
                                && file_path.parent() == old_norm.parent();
                            let same_pkg = file_manifest.is_some()
                                && file_manifest
                                    == workspace::find_package_manifest(old_norm)
                                        .map(|m| workspace::normalize_path(&m));
                            if has_matching_use || same_dir || same_pkg {
                                file_edits.extend(worker_find_qualified_module_edits(
                                    doc,
                                    old_stem,
                                    new_stem,
                                    &mut seen_spans,
                                ));
                            }
                        }
                        if !file_edits.is_empty() {
                            file_edits.sort_by_key(|(pos, _)| *pos);
                            let take = MAX_WORKER_ITEMS.saturating_sub(total_edits);
                            let edits: Vec<Json> =
                                file_edits.into_iter().take(take).map(|(_, e)| e).collect();
                            total_edits = total_edits.saturating_add(edits.len());
                            changes.insert(uri.clone(), Json::Array(edits));
                        }
                    }
                    let out = if changes.is_empty() {
                        Json::Null
                    } else {
                        Json::obj([("changes", Json::Object(changes))])
                    };
                    return reply_ok(id, out);
                }
                let res = analysis::will_rename_files_in_scope_json(&pairs, self.workspace_scope());
                reply_ok(id, res)
            }
            "textDocument/moniker" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        if let (Some((path, ver)), Some(worker)) = (doc_info, self.worker.as_mut())
                        {
                            if worker.is_degraded() {
                                return reply_ok(id, Json::Array(Vec::new()));
                            }
                            if let (Ok(line_u32), Ok(col_u32)) =
                                (u32::try_from(line), u32::try_from(col))
                            {
                                match worker.lsp_query(
                                    "moniker",
                                    &path,
                                    line_u32,
                                    col_u32,
                                    Some(ver),
                                ) {
                                    Ok(_) if worker.is_degraded() => {
                                        return reply_ok(id, Json::Array(Vec::new()));
                                    }
                                    Ok(resp)
                                        if resp.get("ok").and_then(Json::as_bool) == Some(true) =>
                                    {
                                        return reply_ok(id, worker_monikers_to_lsp(&resp));
                                    }
                                    _ => {}
                                }
                            }
                        }
                        let scope = self.workspace_scope();
                        self.docs
                            .get(u)
                            .map(|d| analysis::monikers_in_scope_json(d, scope, line, col))
                            .unwrap_or_else(|| Json::Array(Vec::new()))
                    }
                    _ => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "inlayHint/resolve" => {
                if self.worker.is_some() {
                    let Some(hint) = params else {
                        return reply_ok(id, Json::Null);
                    };
                    let Json::Object(mut map) = hint.clone() else {
                        return reply_ok(id, hint.clone());
                    };
                    let uri = map
                        .get("data")
                        .and_then(|d| d.get("uri"))
                        .and_then(Json::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_WORKER_RESOLVE_URI_BYTES)
                        .map(str::to_owned);
                    let name = map
                        .get("data")
                        .and_then(|d| d.get("name"))
                        .and_then(Json::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_WORKER_RESOLVE_IDENT_BYTES)
                        .map(str::to_owned);
                    let pos_opt = map.get("position").and_then(|p| {
                        let l = u32::try_from(p.get("line")?.as_i64()?).ok()?;
                        let c = u32::try_from(p.get("character")?.as_i64()?).ok()?;
                        Some((l, c))
                    });
                    let target = uri.as_deref().and_then(|u| {
                        let d = self.docs.get(u)?;
                        let (l, c) = name
                            .as_deref()
                            .and_then(|n| worker_find_ident_position(&d.text, n))
                            .or(pos_opt)?;
                        Some((d.path.clone(), d.version.max(0) as u64, l, c))
                    });
                    if let (Some((path, ver, l, c)), Some(worker)) = (target, self.worker.as_mut())
                        && !worker.is_degraded()
                        && let Ok(resp) = worker.lsp_query("hover", &path, l, c, Some(ver))
                        && !worker.is_degraded()
                        && resp.get("ok").and_then(Json::as_bool) == Some(true)
                        && let Some(md) = resp
                            .get("payload")
                            .and_then(|p| p.get("contents"))
                            .and_then(Json::as_str)
                            .map(sanitize_worker_text)
                            .filter(|s| !s.is_empty())
                    {
                        map.insert(
                            "tooltip".to_owned(),
                            Json::obj([("kind", Json::s("markdown")), ("value", Json::s(md))]),
                        );
                    }
                    return reply_ok(id, Json::Object(map));
                }
                let scope = self.workspace_scope();
                let res = params
                    .map(|p| analysis::resolve_inlay_hint_in_scope_json(p, scope))
                    .unwrap_or(Json::Null);
                reply_ok(id, res)
            }
            "textDocument/documentLink" => {
                if self.worker.is_some() {
                    let Some(u) = extract_uri(params) else {
                        return reply_ok(id, Json::Array(Vec::new()));
                    };
                    let doc_info = self
                        .docs
                        .get(u)
                        .map(|d| (d.path.clone(), d.version.max(0) as u64));
                    let sources = workspace::collect_workspace_sources_with_depot(
                        None,
                        self.workspace_scope(),
                    );
                    if let (Some((path, ver)), Some(worker)) = (doc_info, self.worker.as_mut()) {
                        if worker.is_degraded() {
                            return reply_ok(id, Json::Array(Vec::new()));
                        }
                        if let Ok(resp) = worker.lsp_query("document_links", &path, 0, 0, Some(ver))
                        {
                            if worker.is_degraded() {
                                return reply_ok(id, Json::Array(Vec::new()));
                            }
                            if resp.get("ok").and_then(Json::as_bool) == Some(true) {
                                let links = resp
                                    .get("payload")
                                    .and_then(|p| p.get("links"))
                                    .and_then(Json::as_array)
                                    .map(|arr| {
                                        arr.iter()
                                            .take(MAX_WORKER_ITEMS)
                                            .filter_map(|l| {
                                                let range = worker_span_to_lsp_range(l)?;
                                                let module = sanitize_worker_text(
                                                    l.get("module").and_then(Json::as_str)?,
                                                );
                                                let segs: Vec<&str> = module.split("::").collect();
                                                let (target_path, _) =
                                                    sources.iter().find(|(p, _)| {
                                                        worker_path_matches_module_segments(
                                                            p, &segs,
                                                        )
                                                    })?;
                                                let target_uri =
                                                    workspace::path_to_file_uri(target_path);
                                                let tooltip = sanitize_worker_text(&format!(
                                                    "Open {}",
                                                    target_path
                                                        .file_name()
                                                        .and_then(|n| n.to_str())
                                                        .unwrap_or(&module)
                                                ));
                                                Some(Json::obj([
                                                    ("range", range),
                                                    ("target", Json::s(target_uri)),
                                                    ("tooltip", Json::s(tooltip)),
                                                    (
                                                        "data",
                                                        Json::obj([
                                                            ("uri", Json::s(u)),
                                                            ("module", Json::s(module)),
                                                        ]),
                                                    ),
                                                ]))
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                return reply_ok(id, Json::Array(links));
                            }
                        }
                    }
                    return reply_ok(id, Json::Array(Vec::new()));
                }
                let scope = self.workspace_scope();
                let res = extract_uri(params)
                    .and_then(|u| self.docs.get(u))
                    .map(|d| analysis::document_links_in_scope_json(d, scope))
                    .unwrap_or_else(|| Json::Array(Vec::new()));
                reply_ok(id, res)
            }
            "documentLink/resolve" => {
                if self.worker.is_some() {
                    let Some(link) = params else {
                        return reply_ok(id, Json::Null);
                    };
                    let Json::Object(mut map) = link.clone() else {
                        return reply_ok(id, link.clone());
                    };
                    let module = map
                        .get("data")
                        .and_then(|d| d.get("module"))
                        .and_then(Json::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_WORKER_RESOLVE_IDENT_BYTES)
                        .map(str::to_owned);
                    let sources = workspace::collect_workspace_sources_with_depot(
                        None,
                        self.workspace_scope(),
                    );
                    if let Some(module) = module {
                        let segs: Vec<&str> = module.split("::").collect();
                        if let Some((target_path, _)) = sources
                            .iter()
                            .find(|(p, _)| worker_path_matches_module_segments(p, &segs))
                        {
                            let target_uri = workspace::path_to_file_uri(target_path);
                            let open_doc = self
                                .docs
                                .get(&target_uri)
                                .map(|d| (d.path.clone(), d.version.max(0) as u64));
                            let mut tooltip = format!(
                                "Open {}",
                                target_path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or(&module)
                            );
                            if let (Some((path, ver)), Some(worker)) =
                                (open_doc, self.worker.as_mut())
                                && !worker.is_degraded()
                                && let Ok(resp) =
                                    worker.lsp_query("document_symbols", &path, 0, 0, Some(ver))
                                && !worker.is_degraded()
                                && resp.get("ok").and_then(Json::as_bool) == Some(true)
                            {
                                let syms = worker_doc_symbols_to_items(&resp);
                                if !syms.is_empty() {
                                    let names: Vec<String> =
                                        syms.iter().take(5).map(|(n, _, _, _)| n.clone()).collect();
                                    tooltip = format!(
                                        "{tooltip} ({} symbols: {})",
                                        syms.len(),
                                        names.join(", ")
                                    );
                                }
                            }
                            if !self
                                .worker
                                .as_ref()
                                .is_some_and(WorkerSupervisor::is_degraded)
                            {
                                map.insert("target".to_owned(), Json::s(target_uri));
                                map.insert(
                                    "tooltip".to_owned(),
                                    Json::s(sanitize_worker_text(&tooltip)),
                                );
                            }
                        }
                    }
                    return reply_ok(id, Json::Object(map));
                }
                let scope = self.workspace_scope();
                let res = params
                    .map(|p| analysis::resolve_document_link_in_scope_json(p, scope))
                    .unwrap_or(Json::Null);
                reply_ok(id, res)
            }
            "textDocument/codeLens" => {
                let res = match extract_uri(params) {
                    Some(u) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        if let (Some((path, ver)), Some(worker)) = (doc_info, self.worker.as_mut())
                        {
                            if worker.is_degraded() {
                                return reply_ok(id, Json::Array(Vec::new()));
                            }
                            match worker.lsp_query("code_lens", &path, 0, 0, Some(ver)) {
                                Ok(_) if worker.is_degraded() => {
                                    return reply_ok(id, Json::Array(Vec::new()));
                                }
                                Ok(resp)
                                    if resp.get("ok").and_then(Json::as_bool) == Some(true) =>
                                {
                                    return reply_ok(id, worker_code_lens_to_lsp(u, &resp));
                                }
                                _ => {}
                            }
                        }
                        let scope = self.workspace_scope();
                        self.docs
                            .get(u)
                            .map(|d| analysis::code_lens_in_scope_json(d, scope))
                            .unwrap_or_else(|| Json::Array(Vec::new()))
                    }
                    None => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "codeLens/resolve" => {
                if self.worker.is_some() {
                    let Some(lens) = params else {
                        return reply_ok(id, Json::Null);
                    };
                    let Json::Object(map) = lens.clone() else {
                        return reply_ok(id, lens.clone());
                    };
                    let uri = map
                        .get("data")
                        .and_then(|d| d.get("uri"))
                        .and_then(Json::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_WORKER_RESOLVE_URI_BYTES)
                        .map(str::to_owned);
                    let name = map
                        .get("data")
                        .and_then(|d| d.get("name"))
                        .and_then(Json::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_WORKER_RESOLVE_IDENT_BYTES)
                        .map(str::to_owned);
                    let req_line = map
                        .get("range")
                        .and_then(|r| r.get("start"))
                        .and_then(|s| s.get("line"))
                        .and_then(Json::as_i64);
                    let doc_info = uri.as_deref().and_then(|u| {
                        self.docs
                            .get(u)
                            .map(|d| (u.to_owned(), d.path.clone(), d.version.max(0) as u64))
                    });
                    if let (Some((u, path, ver)), Some(target_name), Some(worker)) =
                        (doc_info, name, self.worker.as_mut())
                        && !worker.is_degraded()
                        && let Ok(resp) = worker.lsp_query("code_lens", &path, 0, 0, Some(ver))
                        && !worker.is_degraded()
                        && resp.get("ok").and_then(Json::as_bool) == Some(true)
                        && let Some(items) = worker_code_lens_to_lsp(&u, &resp).as_array()
                        && let Some(found) = items.iter().find(|it| {
                            let same_name = it
                                .get("data")
                                .and_then(|d| d.get("name"))
                                .and_then(Json::as_str)
                                == Some(target_name.as_str());
                            let same_line = req_line.is_none()
                                || it
                                    .get("range")
                                    .and_then(|r| r.get("start"))
                                    .and_then(|s| s.get("line"))
                                    .and_then(Json::as_i64)
                                    == req_line;
                            same_name && same_line
                        })
                    {
                        return reply_ok(id, found.clone());
                    }
                    return reply_ok(id, Json::Object(map));
                }
                let scope = self.workspace_scope();
                let res = params
                    .map(|p| analysis::resolve_code_lens_in_scope_json(p, scope))
                    .unwrap_or(Json::Null);
                reply_ok(id, res)
            }
            "textDocument/prepareCallHierarchy" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Array(Vec::new()))
                                } else {
                                    match worker.lsp_query(
                                        "call_hierarchy",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => {
                                            Some(Json::Array(Vec::new()))
                                        }
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            resp.get("payload")
                                                .and_then(|p| p.get("item"))
                                                .and_then(|item| {
                                                    worker_call_hierarchy_item_to_lsp(u, item)
                                                })
                                                .map(|lsp_item| Json::Array(vec![lsp_item]))
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => {
                                let scope = self.workspace_scope();
                                self.docs
                                    .get(u)
                                    .map(|d| {
                                        analysis::prepare_call_hierarchy_in_scope_json(
                                            d, scope, line, col,
                                        )
                                    })
                                    .unwrap_or_else(|| Json::Array(Vec::new()))
                            }
                        }
                    }
                    _ => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "callHierarchy/incomingCalls" => {
                let res = match params.and_then(|p| p.get("item")) {
                    Some(item) => {
                        let worker_res =
                            match (extract_call_hierarchy_item_loc(item), self.worker.as_mut()) {
                                (Some((uri, line, col)), Some(worker)) => {
                                    if worker.is_degraded() {
                                        Some(Json::Array(Vec::new()))
                                    } else if let Some((path, ver)) = self
                                        .docs
                                        .get(&uri)
                                        .map(|d| (d.path.clone(), d.version.max(0) as u64))
                                    {
                                        match worker.lsp_query(
                                            "call_hierarchy",
                                            &path,
                                            line,
                                            col,
                                            Some(ver),
                                        ) {
                                            Ok(_) if worker.is_degraded() => {
                                                Some(Json::Array(Vec::new()))
                                            }
                                            Ok(resp)
                                                if resp.get("ok").and_then(Json::as_bool)
                                                    == Some(true) =>
                                            {
                                                worker_incoming_calls_to_lsp(&uri, &resp)
                                            }
                                            _ => None,
                                        }
                                    } else {
                                        None
                                    }
                                }
                                (_, Some(worker)) if worker.is_degraded() => {
                                    Some(Json::Array(Vec::new()))
                                }
                                _ => None,
                            };
                        match worker_res {
                            Some(val) => val,
                            None => {
                                let scope = self.workspace_scope();
                                analysis::incoming_calls_in_scope_json(item, scope)
                            }
                        }
                    }
                    None => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "callHierarchy/outgoingCalls" => {
                let res = match params.and_then(|p| p.get("item")) {
                    Some(item) => {
                        let worker_res =
                            match (extract_call_hierarchy_item_loc(item), self.worker.as_mut()) {
                                (Some((uri, line, col)), Some(worker)) => {
                                    if worker.is_degraded() {
                                        Some(Json::Array(Vec::new()))
                                    } else if let Some((path, ver)) = self
                                        .docs
                                        .get(&uri)
                                        .map(|d| (d.path.clone(), d.version.max(0) as u64))
                                    {
                                        match worker.lsp_query(
                                            "call_hierarchy",
                                            &path,
                                            line,
                                            col,
                                            Some(ver),
                                        ) {
                                            Ok(_) if worker.is_degraded() => {
                                                Some(Json::Array(Vec::new()))
                                            }
                                            Ok(resp)
                                                if resp.get("ok").and_then(Json::as_bool)
                                                    == Some(true) =>
                                            {
                                                worker_outgoing_calls_to_lsp(&uri, &resp)
                                            }
                                            _ => None,
                                        }
                                    } else {
                                        None
                                    }
                                }
                                (_, Some(worker)) if worker.is_degraded() => {
                                    Some(Json::Array(Vec::new()))
                                }
                                _ => None,
                            };
                        match worker_res {
                            Some(val) => val,
                            None => {
                                let scope = self.workspace_scope();
                                analysis::outgoing_calls_in_scope_json(item, scope)
                            }
                        }
                    }
                    None => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/prepareTypeHierarchy" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        if let (Some((path, ver)), Some(worker)) = (doc_info, self.worker.as_mut())
                        {
                            if worker.is_degraded() {
                                return reply_ok(id, Json::Array(Vec::new()));
                            }
                            if let (Ok(line_u32), Ok(col_u32)) =
                                (u32::try_from(line), u32::try_from(col))
                            {
                                match worker.lsp_query(
                                    "type_hierarchy",
                                    &path,
                                    line_u32,
                                    col_u32,
                                    Some(ver),
                                ) {
                                    Ok(_) if worker.is_degraded() => {
                                        return reply_ok(id, Json::Array(Vec::new()));
                                    }
                                    Ok(resp)
                                        if resp.get("ok").and_then(Json::as_bool) == Some(true) =>
                                    {
                                        let items = resp
                                            .get("payload")
                                            .and_then(|p| p.get("item"))
                                            .and_then(|it| worker_type_hierarchy_item_to_lsp(u, it))
                                            .map(|it| vec![it])
                                            .unwrap_or_default();
                                        return reply_ok(id, Json::Array(items));
                                    }
                                    _ => {}
                                }
                            }
                        }
                        let scope = self.workspace_scope();
                        self.docs
                            .get(u)
                            .map(|d| {
                                analysis::prepare_type_hierarchy_in_scope_json(d, scope, line, col)
                            })
                            .unwrap_or_else(|| Json::Array(Vec::new()))
                    }
                    _ => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "typeHierarchy/supertypes" => {
                let item = params.and_then(|p| p.get("item"));
                if let (Some(it), Some(worker)) = (item, self.worker.as_mut()) {
                    if worker.is_degraded() {
                        return reply_ok(id, Json::Array(Vec::new()));
                    }
                    if let (Some(uri), Some((line, col))) = (
                        it.get("uri").and_then(Json::as_str),
                        it.get("selectionRange")
                            .and_then(|r| r.get("start"))
                            .and_then(|s| {
                                Some((
                                    u32::try_from(s.get("line")?.as_i64()?).ok()?,
                                    u32::try_from(s.get("character")?.as_i64()?).ok()?,
                                ))
                            }),
                    ) && let Some((path, ver)) = self
                        .docs
                        .get(uri)
                        .map(|d| (d.path.clone(), d.version.max(0) as u64))
                    {
                        match worker.lsp_query("type_hierarchy", &path, line, col, Some(ver)) {
                            Ok(_) if worker.is_degraded() => {
                                return reply_ok(id, Json::Array(Vec::new()));
                            }
                            Ok(resp) if resp.get("ok").and_then(Json::as_bool) == Some(true) => {
                                return reply_ok(
                                    id,
                                    worker_type_hierarchy_list_to_lsp(uri, &resp, "supertypes"),
                                );
                            }
                            _ => {}
                        }
                    }
                }
                let scope = self.workspace_scope();
                let res = item
                    .map(|it| analysis::type_hierarchy_supertypes_in_scope_json(it, scope))
                    .unwrap_or_else(|| Json::Array(Vec::new()));
                reply_ok(id, res)
            }
            "typeHierarchy/subtypes" => {
                let item = params.and_then(|p| p.get("item"));
                if let (Some(it), Some(worker)) = (item, self.worker.as_mut()) {
                    if worker.is_degraded() {
                        return reply_ok(id, Json::Array(Vec::new()));
                    }
                    if let (Some(uri), Some((line, col))) = (
                        it.get("uri").and_then(Json::as_str),
                        it.get("selectionRange")
                            .and_then(|r| r.get("start"))
                            .and_then(|s| {
                                Some((
                                    u32::try_from(s.get("line")?.as_i64()?).ok()?,
                                    u32::try_from(s.get("character")?.as_i64()?).ok()?,
                                ))
                            }),
                    ) && let Some((path, ver)) = self
                        .docs
                        .get(uri)
                        .map(|d| (d.path.clone(), d.version.max(0) as u64))
                    {
                        match worker.lsp_query("type_hierarchy", &path, line, col, Some(ver)) {
                            Ok(_) if worker.is_degraded() => {
                                return reply_ok(id, Json::Array(Vec::new()));
                            }
                            Ok(resp) if resp.get("ok").and_then(Json::as_bool) == Some(true) => {
                                return reply_ok(
                                    id,
                                    worker_type_hierarchy_list_to_lsp(uri, &resp, "subtypes"),
                                );
                            }
                            _ => {}
                        }
                    }
                }
                let scope = self.workspace_scope();
                let res = item
                    .map(|it| analysis::type_hierarchy_subtypes_in_scope_json(it, scope))
                    .unwrap_or_else(|| Json::Array(Vec::new()));
                reply_ok(id, res)
            }
            "textDocument/documentHighlight" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Array(Vec::new()))
                                } else {
                                    match worker.lsp_query(
                                        "document_highlight",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => {
                                            Some(Json::Array(Vec::new()))
                                        }
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            let items: Vec<Json> = resp
                                                .get("payload")
                                                .and_then(|p| p.get("highlights"))
                                                .and_then(Json::as_array)
                                                .map(|arr| {
                                                    arr.iter()
                                                        .take(MAX_WORKER_ITEMS)
                                                        .filter_map(|e| {
                                                            let range =
                                                                worker_span_to_lsp_range(e)?;
                                                            let kind = e
                                                                .get("kind")
                                                                .and_then(Json::as_i64)
                                                                .unwrap_or(1)
                                                                .clamp(1, 3);
                                                            Some(Json::obj([
                                                                ("range", range),
                                                                ("kind", Json::Number(kind)),
                                                            ]))
                                                        })
                                                        .collect()
                                                })
                                                .unwrap_or_default();
                                            Some(Json::Array(items))
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => self
                                .docs
                                .get(u)
                                .map(|d| analysis::document_highlights_json(d, line, col))
                                .unwrap_or_else(|| Json::Array(Vec::new())),
                        }
                    }
                    _ => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/foldingRange" => {
                let res = match extract_uri(params) {
                    Some(u) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Array(Vec::new()))
                                } else {
                                    match worker.lsp_query("folding_range", &path, 0, 0, Some(ver))
                                    {
                                        Ok(_) if worker.is_degraded() => {
                                            Some(Json::Array(Vec::new()))
                                        }
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            let items: Vec<Json> = resp
                                                .get("payload")
                                                .and_then(|p| p.get("ranges"))
                                                .and_then(Json::as_array)
                                                .map(|arr| {
                                                    arr.iter()
                                                        .take(MAX_WORKER_ITEMS)
                                                        .filter_map(|e| {
                                                            let sl = e
                                                                .get("start_line")
                                                                .and_then(Json::as_i64)?
                                                                .max(0);
                                                            let el = e
                                                                .get("end_line")
                                                                .and_then(Json::as_i64)?;
                                                            if el <= sl {
                                                                return None;
                                                            }
                                                            let kind = e
                                                                .get("kind")
                                                                .and_then(Json::as_str)
                                                                .filter(|k| {
                                                                    matches!(
                                                                        *k,
                                                                        "region" | "comment"
                                                                    )
                                                                })
                                                                .unwrap_or("region");
                                                            Some(Json::obj([
                                                                ("startLine", Json::Number(sl)),
                                                                ("endLine", Json::Number(el)),
                                                                ("kind", Json::s(kind)),
                                                            ]))
                                                        })
                                                        .collect()
                                                })
                                                .unwrap_or_default();
                                            Some(Json::Array(items))
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => self
                                .docs
                                .get(u)
                                .map(analysis::folding_ranges_json)
                                .unwrap_or_else(|| Json::Array(Vec::new())),
                        }
                    }
                    None => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/prepareRename" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => {
                        let doc_info = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64));
                        let worker_res = match (doc_info, self.worker.as_mut()) {
                            (Some((path, ver)), Some(worker)) => {
                                if worker.is_degraded() {
                                    Some(Json::Null)
                                } else {
                                    match worker.lsp_query(
                                        "prepare_rename",
                                        &path,
                                        line as u32,
                                        col as u32,
                                        Some(ver),
                                    ) {
                                        Ok(_) if worker.is_degraded() => Some(Json::Null),
                                        Ok(resp)
                                            if resp.get("ok").and_then(Json::as_bool)
                                                == Some(true) =>
                                        {
                                            let payload = resp.get("payload");
                                            if payload
                                                .and_then(|p| p.get("valid"))
                                                .and_then(Json::as_bool)
                                                == Some(true)
                                            {
                                                let range =
                                                    payload.and_then(worker_span_to_lsp_range);
                                                let placeholder = payload
                                                    .and_then(|p| p.get("placeholder"))
                                                    .and_then(Json::as_str)
                                                    .map(sanitize_worker_text)
                                                    .filter(|s| !s.is_empty());
                                                match (range, placeholder) {
                                                    (Some(r), Some(ph)) => Some(Json::obj([
                                                        ("range", r),
                                                        ("placeholder", Json::s(ph)),
                                                    ])),
                                                    _ => Some(Json::Null),
                                                }
                                            } else {
                                                Some(Json::Null)
                                            }
                                        }
                                        _ => None,
                                    }
                                }
                            }
                            _ => None,
                        };
                        match worker_res {
                            Some(val) => val,
                            None => self
                                .docs
                                .get(u)
                                .map(|d| analysis::prepare_rename_json(d, line, col))
                                .unwrap_or(Json::Null),
                        }
                    }
                    _ => Json::Null,
                };
                reply_ok(id, res)
            }
            "textDocument/rename" => {
                let new_name = params.and_then(|p| p.get("newName")).and_then(Json::as_str);
                match (extract_uri(params), extract_pos(params), new_name) {
                    (Some(u), Some((line, col)), Some(name)) => {
                        if !is_valid_worker_rename_ident(name) {
                            return id
                                .map(|req_id| {
                                    vec![error_response(
                                        req_id,
                                        -32602,
                                        &format!(
                                            "invalid Shulni identifier: {}",
                                            sanitize_error_token(name)
                                        ),
                                    )]
                                })
                                .unwrap_or_default();
                        }
                        let Some(doc_info) = self
                            .docs
                            .get(u)
                            .map(|d| (d.path.clone(), d.version.max(0) as u64))
                        else {
                            return id
                                .map(|req_id| {
                                    vec![error_response(req_id, -32602, "document not open")]
                                })
                                .unwrap_or_default();
                        };
                        if let Some(worker) = self.worker.as_mut() {
                            if worker.is_degraded() {
                                return reply_ok(id, Json::Null);
                            }
                            match worker.lsp_query(
                                "rename",
                                &doc_info.0,
                                line as u32,
                                col as u32,
                                Some(doc_info.1),
                            ) {
                                Ok(_) if worker.is_degraded() => {
                                    return reply_ok(id, Json::Null);
                                }
                                Ok(resp)
                                    if resp.get("ok").and_then(Json::as_bool) == Some(true) =>
                                {
                                    let payload = resp.get("payload");
                                    if payload.and_then(|p| p.get("valid")).and_then(Json::as_bool)
                                        != Some(true)
                                    {
                                        return reply_ok(id, Json::Null);
                                    }
                                    let edits: Vec<Json> = payload
                                        .and_then(|p| p.get("locations"))
                                        .and_then(Json::as_array)
                                        .map(|arr| {
                                            arr.iter()
                                                .take(MAX_WORKER_ITEMS)
                                                .filter_map(|e| {
                                                    let range = worker_span_to_lsp_range(e)?;
                                                    Some(Json::obj([
                                                        ("range", range),
                                                        ("newText", Json::s(name.to_owned())),
                                                    ]))
                                                })
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    if edits.is_empty() {
                                        return reply_ok(id, Json::Null);
                                    }
                                    let mut changes = BTreeMap::new();
                                    changes.insert(u.to_owned(), Json::Array(edits));
                                    return reply_ok(
                                        id,
                                        Json::obj([("changes", Json::Object(changes))]),
                                    );
                                }
                                _ => {}
                            }
                        }
                        let Some(doc) = self.docs.get(u) else {
                            return id
                                .map(|req_id| {
                                    vec![error_response(req_id, -32602, "document not open")]
                                })
                                .unwrap_or_default();
                        };
                        let scope = self.workspace_scope();
                        match analysis::rename_in_scope_json(doc, scope, line, col, name) {
                            Ok(edit) => reply_ok(id, edit),
                            Err(msg) => id
                                .map(|req_id| vec![error_response(req_id, -32602, &msg)])
                                .unwrap_or_default(),
                        }
                    }
                    _ => id
                        .map(|req_id| {
                            vec![error_response(
                                req_id,
                                -32602,
                                "missing textDocument, position, or newName",
                            )]
                        })
                        .unwrap_or_default(),
                }
            }
            other => match id {
                Some(req_id) => vec![error_response(
                    req_id,
                    -32601,
                    &format!("Method not found: {other}"),
                )],
                None => Vec::new(),
            },
        }
    }
}

fn extract_uri(params: Option<&Json>) -> Option<&str> {
    params
        .and_then(|p| p.get("textDocument"))
        .and_then(|td| td.get("uri"))
        .and_then(Json::as_str)
}

fn extract_pos(params: Option<&Json>) -> Option<(usize, usize)> {
    let pos = params?.get("position")?;
    let line = pos.get("line")?.as_i64()?;
    let col = pos.get("character")?.as_i64()?;
    if line < 0 || col < 0 {
        return None;
    }
    Some((usize::try_from(line).ok()?, usize::try_from(col).ok()?))
}

fn parse_range(val: Option<&Json>) -> Option<(usize, usize, usize, usize)> {
    let range = val?;
    let start = range.get("start")?;
    let end = range.get("end")?;
    let sl = usize::try_from(start.get("line")?.as_i64()?).ok()?;
    let sc = usize::try_from(start.get("character")?.as_i64()?).ok()?;
    let el = usize::try_from(end.get("line")?.as_i64()?).ok()?;
    let ec = usize::try_from(end.get("character")?.as_i64()?).ok()?;
    Some((sl, sc, el, ec))
}

fn reply_ok(id: Option<Json>, result: Json) -> Vec<String> {
    let Some(req_id) = id else {
        return Vec::new();
    };
    let resp = Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", req_id),
        ("result", result),
    ]);
    vec![json::to_json_string(&resp)]
}

fn error_response(id: Json, code: i64, message: &str) -> String {
    let resp = Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", id),
        (
            "error",
            Json::obj([("code", Json::Number(code)), ("message", Json::s(message))]),
        ),
    ]);
    json::to_json_string(&resp)
}

/// Keeps `outgoing` inside the transport frame limit, so one large result cannot stop the server.
///
/// An oversized reply to request `id` becomes a `-32603` error. An oversized notification,
/// or an error that is still too large, is dropped.
fn fit_message_limit(outgoing: String, id: Option<&Json>) -> Option<String> {
    if outgoing.len() <= transport::MAX_LSP_MESSAGE_BYTES {
        return Some(outgoing);
    }
    let error = error_response(
        id?.clone(),
        -32603,
        &format!(
            "Response of {} bytes exceeds the {} byte LSP message limit.",
            outgoing.len(),
            transport::MAX_LSP_MESSAGE_BYTES
        ),
    );
    (error.len() <= transport::MAX_LSP_MESSAGE_BYTES).then_some(error)
}

fn publish_diagnostics(uri: &str, version: Option<i64>, diagnostics: Json) -> String {
    let mut params = vec![("uri", Json::s(uri)), ("diagnostics", diagnostics)];
    if let Some(v) = version {
        params.push(("version", Json::Number(v)));
    }
    let notif = Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s("textDocument/publishDiagnostics")),
        ("params", Json::obj(params)),
    ]);
    json::to_json_string(&notif)
}

fn lsp_point_range(sl: i64, sc: i64, el: i64, ec: i64) -> Json {
    Json::obj([
        (
            "start",
            Json::obj([
                ("line", Json::Number(sl.max(0))),
                ("character", Json::Number(sc.max(0))),
            ]),
        ),
        (
            "end",
            Json::obj([
                ("line", Json::Number(el.max(0))),
                ("character", Json::Number(ec.max(0))),
            ]),
        ),
    ])
}

fn degraded_lsp_diagnostics() -> Json {
    Json::Array(vec![Json::obj([
        ("range", lsp_point_range(0, 0, 0, 0)),
        ("severity", Json::Number(2)),
        ("code", Json::s("LSP_WORKER_DEGRADED")),
        ("source", Json::s("srx-sn-worker")),
        (
            "message",
            Json::s("srx-sn worker degraded after 3 restarts; read-only diagnostics mode active."),
        ),
    ])])
}

const MAX_WORKER_DIAGNOSTICS: usize = 512;
const MAX_WORKER_ITEMS: usize = 512;
const MAX_WORKER_LINKED_RANGES: usize = 64;
const MAX_WORKER_SELECTION_DEPTH: usize = 64;
const MAX_WORKER_RENAME_IDENT_BYTES: usize = 256;
const MAX_WORKER_WORD_PATTERN_BYTES: usize = 256;
const MAX_LSP_ERROR_TOKEN_BYTES: usize = 128;
const MAX_ON_TYPE_INDENT_LEVEL: usize = 32;
const MAX_WORKER_RESOLVE_URI_BYTES: usize = 4_096;
const MAX_WORKER_RESOLVE_IDENT_BYTES: usize = 256;
const MAX_WORKER_SEMANTIC_INTS: usize = 20_480;

fn worker_formatting_edits_to_lsp(end_pos: (u32, u32), resp: &Json) -> Option<Json> {
    let payload = resp.get("payload")?;
    if payload.get("changed").and_then(Json::as_bool) == Some(false) {
        return Some(Json::Array(Vec::new()));
    }
    let formatted = payload
        .get("formatted")
        .and_then(Json::as_str)
        .filter(|s| s.len() <= MAX_DOCUMENT_BYTES)?;
    Some(Json::Array(vec![Json::obj([
        (
            "range",
            lsp_point_range(0, 0, i64::from(end_pos.0), i64::from(end_pos.1)),
        ),
        ("newText", Json::s(formatted.to_owned())),
    ])]))
}

fn worker_organize_imports_edit_to_lsp(resp: &Json) -> Option<Json> {
    let edit = resp.get("payload").and_then(|p| p.get("edit"))?;
    let sl = u32::try_from(edit.get("start_line")?.as_i64()?).ok()?;
    let sc = u32::try_from(edit.get("start_col")?.as_i64()?).ok()?;
    let el = u32::try_from(edit.get("end_line")?.as_i64()?).ok()?;
    let ec = u32::try_from(edit.get("end_col")?.as_i64()?).ok()?;
    if el < sl || (el == sl && ec < sc) {
        return None;
    }
    let raw_text = edit.get("new_text").and_then(Json::as_str)?;
    if raw_text.len() > MAX_DOCUMENT_BYTES {
        return None;
    }
    Some(Json::obj([
        (
            "range",
            lsp_point_range(i64::from(sl), i64::from(sc), i64::from(el), i64::from(ec)),
        ),
        ("newText", Json::s(sanitize_worker_text(raw_text))),
    ]))
}

fn worker_on_type_newline_json(doc: &DocumentState, line0: usize) -> Json {
    let lines: Vec<&str> = doc.text.lines().collect();
    let Some(&cur_line) = lines.get(line0) else {
        return Json::Array(Vec::new());
    };
    let mut depth = 0usize;
    for &line in &lines[..line0] {
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                break;
            }
            if b == b'"' {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    let done = bytes[i] == b'"';
                    i += 1;
                    if done {
                        break;
                    }
                }
                continue;
            }
            if b == b'{' {
                depth = depth.saturating_add(1).min(MAX_ON_TYPE_INDENT_LEVEL);
            } else if b == b'}' {
                depth = depth.saturating_sub(1);
            }
            i += 1;
        }
    }
    if cur_line.trim_start().starts_with('}') {
        depth = depth.saturating_sub(1);
    }
    let desired = "    ".repeat(depth);
    let ws_bytes = cur_line.len() - cur_line.trim_start_matches([' ', '\t']).len();
    if cur_line[..ws_bytes] == desired {
        return Json::Array(Vec::new());
    }
    let ws_col =
        u32::try_from(doc.position_encoding.units(&cur_line[..ws_bytes])).unwrap_or(u32::MAX);
    let line_u32 = u32::try_from(line0).unwrap_or(u32::MAX);
    Json::Array(vec![Json::obj([
        (
            "range",
            lsp_point_range(
                i64::from(line_u32),
                0,
                i64::from(line_u32),
                i64::from(ws_col),
            ),
        ),
        ("newText", Json::s(desired)),
    ])])
}

fn worker_path_matches_module_segments(path: &Path, segs: &[&str]) -> bool {
    if segs.len() < 2
        || segs.len() > 32
        || segs.iter().any(|s| {
            s.is_empty()
                || s.len() > MAX_WORKER_RESOLVE_IDENT_BYTES
                || !s.bytes().all(worker_is_ident_byte)
        })
    {
        return false;
    }
    let mod_stem = format!("{}.sn", segs[segs.len() - 2]);
    if path.file_name().and_then(|n| n.to_str()) != Some(mod_stem.as_str()) {
        return false;
    }
    if segs.len() >= 3 {
        let hint = segs[segs.len() - 3];
        let hint_hyphen = hint.replace('_', "-");
        let hint_under = hint.replace('-', "_");
        let Some(parent) = path.parent() else {
            return false;
        };
        let matched = parent.components().any(|comp| {
            matches!(
                comp,
                std::path::Component::Normal(c)
                    if c.to_str().is_some_and(|s| s == hint_hyphen || s == hint_under)
            )
        });
        if !matched {
            return false;
        }
    }
    true
}

fn worker_is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn worker_find_ident_position(text: &str, ident: &str) -> Option<(u32, u32)> {
    if ident.is_empty() || ident.len() > MAX_WORKER_RESOLVE_IDENT_BYTES {
        return None;
    }
    let needle = ident.as_bytes();
    for (line0, raw_line) in text.lines().enumerate() {
        let bytes = raw_line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                break;
            }
            if b == b'"' {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    let done = bytes[i] == b'"';
                    i += 1;
                    if done {
                        break;
                    }
                }
                continue;
            }
            if worker_is_ident_byte(b) {
                let start = i;
                while i < bytes.len() && worker_is_ident_byte(bytes[i]) {
                    i += 1;
                }
                if &bytes[start..i] == needle {
                    return Some((u32::try_from(line0).ok()?, u32::try_from(start).ok()?));
                }
                continue;
            }
            i += 1;
        }
    }
    None
}

fn worker_find_qualified_module_edits(
    doc: &DocumentState,
    old_stem: &str,
    new_stem: &str,
    seen_spans: &mut BTreeSet<(usize, usize)>,
) -> Vec<(usize, Json)> {
    let needle = old_stem.as_bytes();
    let index = crate::text_pos::LineIndex::new(&doc.text, doc.position_encoding);
    let mut edits = Vec::new();
    let mut offset = 0usize;
    for (line0, raw_line) in doc.text.split('\n').enumerate() {
        let line_start = offset;
        offset = offset.saturating_add(raw_line.len()).saturating_add(1);
        let bytes = raw_line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                break;
            }
            if b == b'"' {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    let done = bytes[i] == b'"';
                    i += 1;
                    if done {
                        break;
                    }
                }
                continue;
            }
            if worker_is_ident_byte(b) {
                let start = i;
                while i < bytes.len() && worker_is_ident_byte(bytes[i]) {
                    i += 1;
                }
                let followed_by_sep = bytes.get(i..i.saturating_add(2)) == Some(b"::");
                let preceded_by_sep = start >= 2 && bytes.get(start - 2..start) == Some(b"::");
                let abs_start = line_start.saturating_add(start);
                let abs_end = line_start.saturating_add(i);
                if &bytes[start..i] == needle
                    && followed_by_sep
                    && !preceded_by_sep
                    && seen_spans.insert((abs_start, abs_end))
                {
                    let sc = index.column(line0, start);
                    let ec = index.column(line0, i);
                    let Ok(line_u32) = u32::try_from(line0) else {
                        break;
                    };
                    edits.push((
                        abs_start,
                        Json::obj([
                            (
                                "range",
                                lsp_point_range(
                                    i64::from(line_u32),
                                    i64::from(sc),
                                    i64::from(line_u32),
                                    i64::from(ec),
                                ),
                            ),
                            ("newText", Json::s(new_stem.to_owned())),
                        ]),
                    ));
                }
                continue;
            }
            i += 1;
        }
    }
    edits
}

fn worker_doc_symbols_to_items(resp: &Json) -> Vec<(String, String, i64, Json)> {
    resp.get("payload")
        .and_then(|p| p.get("symbols"))
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .take(MAX_WORKER_ITEMS)
                .filter_map(|e| {
                    let name = sanitize_worker_text(e.get("name").and_then(Json::as_str)?);
                    if name.is_empty() {
                        return None;
                    }
                    let detail =
                        sanitize_worker_text(e.get("detail").and_then(Json::as_str).unwrap_or(""));
                    let kind = match e.get("kind") {
                        None | Some(Json::Null) => 12,
                        Some(v) => {
                            let k = v.as_i64()?;
                            if !(1..=26).contains(&k) {
                                return None;
                            }
                            k
                        }
                    };
                    let sl = e
                        .get("line")
                        .and_then(Json::as_i64)
                        .unwrap_or(1)
                        .saturating_sub(1)
                        .max(0);
                    let sc = e
                        .get("col")
                        .and_then(Json::as_i64)
                        .unwrap_or(1)
                        .saturating_sub(1)
                        .max(0);
                    let ec = sc.saturating_add(name.chars().count() as i64);
                    Some((name, detail, kind, lsp_point_range(sl, sc, sl, ec)))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn worker_semantic_tokens_raw(resp: &Json) -> Option<Vec<u32>> {
    let arr = resp
        .get("payload")
        .and_then(|p| p.get("data"))
        .and_then(Json::as_array)?;
    if arr.len() > MAX_WORKER_SEMANTIC_INTS || arr.len() % 5 != 0 {
        return None;
    }
    let max_tok_type = analysis::SEMANTIC_TOKEN_TYPES.len() as u32;
    let mod_mask = (1u32 << analysis::SEMANTIC_TOKEN_MODIFIERS.len()) - 1;
    let mut out = Vec::with_capacity(arr.len());
    for (idx, v) in arr.iter().enumerate() {
        let n = v.as_i64()?;
        let val = u32::try_from(n).ok()?;
        match idx % 5 {
            3 if val >= max_tok_type => return None,
            4 if (val & !mod_mask) != 0 => return None,
            _ => {}
        }
        out.push(val);
    }
    Some(out)
}

fn worker_semantic_tokens_full_json(result_id: &str, raw: &[u32]) -> Json {
    Json::obj([
        ("resultId", Json::s(result_id)),
        (
            "data",
            Json::Array(raw.iter().map(|v| Json::Number(i64::from(*v))).collect()),
        ),
    ])
}

fn worker_semantic_tokens_delta_json(result_id: &str, prev: &[u32], next: &[u32]) -> Json {
    let mut prefix = 0usize;
    while prefix < prev.len() && prefix < next.len() && prev[prefix] == next[prefix] {
        prefix += 1;
    }
    let mut prev_end = prev.len();
    let mut next_end = next.len();
    while prev_end > prefix && next_end > prefix && prev[prev_end - 1] == next[next_end - 1] {
        prev_end -= 1;
        next_end -= 1;
    }
    let edits = if prefix == prev_end && prefix == next_end {
        Vec::new()
    } else {
        vec![Json::obj([
            ("start", Json::Number(prefix as i64)),
            ("deleteCount", Json::Number((prev_end - prefix) as i64)),
            (
                "data",
                Json::Array(
                    next[prefix..next_end]
                        .iter()
                        .map(|v| Json::Number(i64::from(*v)))
                        .collect(),
                ),
            ),
        ])]
    };
    Json::obj([
        ("resultId", Json::s(result_id)),
        ("edits", Json::Array(edits)),
    ])
}

fn worker_semantic_tokens_range_json(
    raw: &[u32],
    sl: usize,
    sc: usize,
    el: usize,
    ec: usize,
) -> Json {
    let mut data = Vec::new();
    let mut abs_line = 0usize;
    let mut abs_col = 0usize;
    let mut out_line = 0usize;
    let mut out_col = 0usize;
    for chunk in raw.as_chunks::<5>().0 {
        let dl = chunk[0] as usize;
        let ds = chunk[1] as usize;
        let len = chunk[2] as usize;
        abs_line = abs_line.saturating_add(dl);
        abs_col = if dl == 0 {
            abs_col.saturating_add(ds)
        } else {
            ds
        };
        let tok_end = abs_col.saturating_add(len);
        let in_range = abs_line >= sl
            && abs_line <= el
            && !(abs_line == sl && tok_end <= sc)
            && !(abs_line == el && abs_col >= ec);
        if in_range {
            let odl = abs_line.saturating_sub(out_line);
            let ods = if odl == 0 {
                abs_col.saturating_sub(out_col)
            } else {
                abs_col
            };
            data.push(Json::Number(odl as i64));
            data.push(Json::Number(ods as i64));
            data.push(Json::Number(i64::from(chunk[2])));
            data.push(Json::Number(i64::from(chunk[3])));
            data.push(Json::Number(i64::from(chunk[4])));
            out_line = abs_line;
            out_col = abs_col;
        }
    }
    Json::obj([("data", Json::Array(data))])
}

fn worker_inlay_hints_to_lsp(uri: &str, resp: &Json, sl: usize, el: usize) -> Json {
    let items: Vec<Json> = resp
        .get("payload")
        .and_then(|p| p.get("hints"))
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .take(MAX_WORKER_ITEMS)
                .filter_map(|h| {
                    let line0 = h
                        .get("line")
                        .and_then(Json::as_i64)?
                        .saturating_sub(1)
                        .max(0);
                    let line_u = usize::try_from(line0).ok()?;
                    if line_u < sl || line_u > el {
                        return None;
                    }
                    let col0 = h
                        .get("col")
                        .and_then(Json::as_i64)?
                        .saturating_sub(1)
                        .max(0);
                    let label = sanitize_worker_text(h.get("label").and_then(Json::as_str)?);
                    let kind = h
                        .get("kind")
                        .and_then(Json::as_i64)
                        .unwrap_or(1)
                        .clamp(1, 2);
                    let mut fields = vec![
                        (
                            "position",
                            Json::obj([
                                ("line", Json::Number(line0)),
                                ("character", Json::Number(col0)),
                            ]),
                        ),
                        ("label", Json::s(label)),
                        ("kind", Json::Number(kind)),
                    ];
                    if let Some(name) = h.get("name").and_then(Json::as_str) {
                        fields.push((
                            "data",
                            Json::obj([
                                ("uri", Json::s(uri)),
                                ("name", Json::s(sanitize_worker_text(name))),
                            ]),
                        ));
                    }
                    Some(Json::obj(fields))
                })
                .collect()
        })
        .unwrap_or_default();
    Json::Array(items)
}

fn worker_code_lens_to_lsp(uri: &str, resp: &Json) -> Json {
    const ALLOWED_COMMANDS: &[&str] = &[
        "shulni.showReferences",
        "sn-lsp.showReferences",
        "sn-lsp.showImplementations",
    ];
    let items: Vec<Json> = resp
        .get("payload")
        .and_then(|p| p.get("lenses"))
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .take(MAX_WORKER_ITEMS)
                .filter_map(|l| {
                    let range = worker_span_to_lsp_range(l)?;
                    let title = sanitize_worker_text(l.get("title").and_then(Json::as_str)?);
                    let command = match l.get("command").and_then(Json::as_str) {
                        None => "shulni.showReferences",
                        Some(cmd) if ALLOWED_COMMANDS.contains(&cmd) => cmd,
                        Some(_) => return None,
                    };
                    let mut fields = vec![
                        ("range", range),
                        (
                            "command",
                            Json::obj([("title", Json::s(title)), ("command", Json::s(command))]),
                        ),
                    ];
                    if let Some(name) = l.get("name").and_then(Json::as_str) {
                        const ALLOWED_LENS_KINDS: &[&str] =
                            &["callers", "implementations", "references"];
                        let kind = match l.get("kind") {
                            None | Some(Json::Null) => "callers",
                            Some(v) => {
                                let k = v.as_str()?;
                                if !ALLOWED_LENS_KINDS.contains(&k) {
                                    return None;
                                }
                                k
                            }
                        };
                        fields.push((
                            "data",
                            Json::obj([
                                ("uri", Json::s(uri)),
                                ("name", Json::s(sanitize_worker_text(name))),
                                ("kind", Json::s(kind)),
                            ]),
                        ));
                    }
                    Some(Json::obj(fields))
                })
                .collect()
        })
        .unwrap_or_default();
    Json::Array(items)
}

fn worker_monikers_to_lsp(resp: &Json) -> Json {
    const ALLOWED_UNIQUES: &[&str] = &[
        "document",
        "project",
        "group",
        "scheme",
        "global",
        "workspace",
    ];
    const ALLOWED_KINDS: &[&str] = &["import", "export", "local"];
    let items: Vec<Json> = resp
        .get("payload")
        .and_then(|p| p.get("monikers"))
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .take(MAX_WORKER_ITEMS)
                .filter_map(|m| {
                    let scheme = match m.get("scheme").and_then(Json::as_str) {
                        None => "shulni",
                        Some("shulni") => "shulni",
                        Some(_) => return None,
                    };
                    let identifier =
                        sanitize_worker_text(m.get("identifier").and_then(Json::as_str)?);
                    let unique = match m.get("unique").and_then(Json::as_str) {
                        None => "workspace",
                        Some(u) if ALLOWED_UNIQUES.contains(&u) => u,
                        Some(_) => return None,
                    };
                    let kind = match m.get("kind").and_then(Json::as_str) {
                        None => "local",
                        Some(k) if ALLOWED_KINDS.contains(&k) => k,
                        Some(_) => return None,
                    };
                    Some(Json::obj([
                        ("scheme", Json::s(scheme)),
                        ("identifier", Json::s(identifier)),
                        ("unique", Json::s(unique)),
                        ("kind", Json::s(kind)),
                    ]))
                })
                .collect()
        })
        .unwrap_or_default();
    Json::Array(items)
}

fn worker_type_hierarchy_item_to_lsp(uri: &str, item: &Json) -> Option<Json> {
    let name = sanitize_worker_text(item.get("name").and_then(Json::as_str)?);
    if name.is_empty() {
        return None;
    }
    let kind = match item.get("kind") {
        None | Some(Json::Null) => 23,
        Some(v) => {
            let k = v.as_i64()?;
            if !(1..=26).contains(&k) {
                return None;
            }
            k
        }
    };
    let range = worker_span_to_lsp_range(item)?;
    Some(Json::obj([
        ("name", Json::s(name)),
        ("kind", Json::Number(kind)),
        ("uri", Json::s(uri)),
        ("range", range.clone()),
        ("selectionRange", range),
    ]))
}

fn worker_type_hierarchy_list_to_lsp(uri: &str, resp: &Json, key: &str) -> Json {
    let items: Vec<Json> = resp
        .get("payload")
        .and_then(|p| p.get(key))
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .take(MAX_WORKER_ITEMS)
                .filter_map(|it| worker_type_hierarchy_item_to_lsp(uri, it))
                .collect()
        })
        .unwrap_or_default();
    Json::Array(items)
}

const WORKER_RESERVED_IDENTIFIERS: &[&str] = &[
    "pub",
    "fn",
    "let",
    "mut",
    "struct",
    "enum",
    "interface",
    "impl",
    "use",
    "const",
    "extern",
    "match",
    "if",
    "else",
    "while",
    "for",
    "in",
    "return",
    "break",
    "continue",
    "true",
    "false",
    "requires",
    "ensures",
    "async",
    "await",
    "unsafe",
    "macro",
    "dyn",
    "yield",
    "goto",
    "setjmp",
    "Unit",
    "Bool",
    "U8",
    "U16",
    "U32",
    "U64",
    "I8",
    "I16",
    "I32",
    "I64",
    "F32",
    "F64",
    "Str",
    "Bytes",
    "Option",
    "Result",
    "Handle",
    "Secret",
    "LockGuard",
    "Some",
    "None",
    "Ok",
    "Err",
];

fn is_valid_worker_rename_ident(name: &str) -> bool {
    if name.len() > MAX_WORKER_RENAME_IDENT_BYTES {
        return false;
    }
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    if !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return false;
    }
    !WORKER_RESERVED_IDENTIFIERS.contains(&name)
}

fn sanitize_worker_text(raw: &str) -> String {
    crate::scrub::scrub_and_strip_terminal_escapes(raw)
}

fn sanitize_error_token(raw: &str) -> String {
    const MAX_SCAN_BYTES: usize = 4_096;
    let mut scan_end = raw.len().min(MAX_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let scrubbed = sanitize_worker_text(&raw[..scan_end]);
    let cleaned: String = scrubbed
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect();
    let mut end = cleaned.len().min(MAX_LSP_ERROR_TOKEN_BYTES);
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    cleaned[..end].to_owned()
}

fn is_nonzero_lower_hex_64(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && raw.bytes().any(|b| b != b'0')
}

fn sanitize_graph_summary_wit_contract(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_GRAPH_SUMMARY_WIT_CONTRACT_BYTES {
        return None;
    }
    if !raw
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'@' | b'.' | b'-' | b'_' | b'/'))
    {
        return None;
    }
    if sanitize_worker_text(raw) != raw {
        return None;
    }
    Some(raw.to_owned())
}

fn sanitize_graph_summary_error(raw: &str) -> String {
    const MAX_SCAN_BYTES: usize = 4_096;
    let mut scan_end = raw.len().min(MAX_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let scrubbed = sanitize_worker_text(&raw[..scan_end]);
    let cleaned: String = scrubbed
        .chars()
        .map(|c| {
            if c.is_control() || crate::scrub::is_disallowed_invisible(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim_ascii();
    let mut end = trimmed.len().min(MAX_GRAPH_SUMMARY_ERROR_BYTES);
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].to_owned()
}

fn worker_graph_summary_to_lsp(envelope: &Json) -> Option<Json> {
    let payload = envelope.get("payload")?.as_object()?;
    if let Some(kind) = payload.get("kind")
        && kind.as_str() != Some("graph_summary")
    {
        return None;
    }
    if payload.contains_key("error") {
        if payload.contains_key("root_blake3") {
            return None;
        }
        let raw_err = payload.get("error").and_then(Json::as_str)?;
        let wit_contract = if payload.contains_key("wit_contract") {
            Some(
                payload
                    .get("wit_contract")
                    .and_then(Json::as_str)
                    .and_then(sanitize_graph_summary_wit_contract)?,
            )
        } else {
            None
        };
        let mut out = BTreeMap::new();
        out.insert("kind".to_owned(), Json::s("graph_summary"));
        out.insert(
            "error".to_owned(),
            Json::s(sanitize_graph_summary_error(raw_err)),
        );
        if let Some(wc) = wit_contract {
            out.insert("wit_contract".to_owned(), Json::s(wc));
        }
        return Some(Json::Object(out));
    }
    let root = payload
        .get("root_blake3")
        .and_then(Json::as_str)
        .filter(|s| is_nonzero_lower_hex_64(s))?;
    let node_count = payload
        .get("node_count")
        .and_then(Json::as_i64)
        .filter(|n| (0..=MAX_GRAPH_SUMMARY_COUNT).contains(n))?;
    let wit_contract = payload
        .get("wit_contract")
        .and_then(Json::as_str)
        .and_then(sanitize_graph_summary_wit_contract)?;
    let modules = if payload.contains_key("modules") {
        Some(
            payload
                .get("modules")
                .and_then(Json::as_i64)
                .filter(|n| (0..=MAX_GRAPH_SUMMARY_COUNT).contains(n))?,
        )
    } else {
        None
    };
    let mut out = BTreeMap::new();
    out.insert("kind".to_owned(), Json::s("graph_summary"));
    out.insert("root_blake3".to_owned(), Json::s(root));
    out.insert("node_count".to_owned(), Json::Number(node_count));
    if let Some(m) = modules {
        out.insert("modules".to_owned(), Json::Number(m));
    }
    out.insert("wit_contract".to_owned(), Json::s(wit_contract));
    Some(Json::Object(out))
}

fn worker_linked_editing_to_lsp(envelope: &Json) -> Option<Json> {
    const DEFAULT_WORD_PATTERN: &str = "[A-Za-z_][A-Za-z0-9_]*";
    let linked = envelope.get("payload").and_then(|p| p.get("linked"))?;
    let ranges_arr = linked.get("ranges").and_then(Json::as_array)?;
    let ranges: Vec<Json> = ranges_arr
        .iter()
        .take(MAX_WORKER_LINKED_RANGES)
        .filter_map(worker_span_to_lsp_range)
        .collect();
    if ranges.is_empty() {
        return None;
    }
    let pat = linked
        .get("word_pattern")
        .and_then(Json::as_str)
        .map(sanitize_worker_text)
        .filter(|s| {
            !s.is_empty() && s.len() <= MAX_WORKER_WORD_PATTERN_BYTES && !s.contains(['\n', '\t'])
        })
        .unwrap_or_else(|| DEFAULT_WORD_PATTERN.to_owned());
    Some(Json::obj([
        ("ranges", Json::Array(ranges)),
        ("wordPattern", Json::s(pat)),
    ]))
}

fn worker_span_to_lsp_range(entry: &Json) -> Option<Json> {
    let sl = entry
        .get("line")
        .and_then(Json::as_i64)?
        .saturating_sub(1)
        .max(0);
    let sc = entry
        .get("col")
        .and_then(Json::as_i64)?
        .saturating_sub(1)
        .max(0);
    let ec = entry
        .get("end_col")
        .and_then(Json::as_i64)
        .map(|c| c.saturating_sub(1).max(sc))
        .unwrap_or(sc);
    Some(lsp_point_range(sl, sc, sl, ec))
}

fn worker_diags_to_lsp(envelope: &Json) -> Json {
    let Some(arr) = envelope.get("diagnostics").and_then(Json::as_array) else {
        return Json::Array(Vec::new());
    };
    let mut out = Vec::with_capacity(arr.len().min(MAX_WORKER_DIAGNOSTICS));
    for d in arr.iter().take(MAX_WORKER_DIAGNOSTICS) {
        let raw_code = d.get("code").and_then(Json::as_str).unwrap_or("SN_ERR");
        let clean_code = sanitize_error_token(raw_code);
        let code = if clean_code.is_empty() {
            "SN_ERR".to_owned()
        } else {
            clean_code
        };
        let sev = match d.get("severity").and_then(Json::as_str) {
            Some("error") => 1,
            Some("warning") => 2,
            _ => 3,
        };
        let line0 = d
            .get("line")
            .and_then(Json::as_i64)
            .unwrap_or(1)
            .saturating_sub(1)
            .max(0);
        let col0 = d
            .get("col")
            .and_then(Json::as_i64)
            .unwrap_or(1)
            .saturating_sub(1)
            .max(0);
        let message = sanitize_worker_text(d.get("message").and_then(Json::as_str).unwrap_or(""));
        let source = if code == "LSP_WORKER_DEGRADED" {
            "srx-sn-worker"
        } else {
            "srx-sn"
        };
        out.push(Json::obj([
            ("range", lsp_point_range(line0, col0, line0, col0)),
            ("severity", Json::Number(sev)),
            ("code", Json::s(code)),
            ("source", Json::s(source)),
            ("message", Json::s(message)),
        ]));
    }
    Json::Array(out)
}

fn worker_selection_chain(envelope: &Json) -> Option<Json> {
    let ranges = envelope
        .get("payload")
        .and_then(|p| p.get("ranges"))
        .and_then(Json::as_array)?;
    if ranges.is_empty() {
        return None;
    }
    let mut parent: Option<Json> = None;
    for r in ranges.iter().take(MAX_WORKER_SELECTION_DEPTH).rev() {
        let sl = r.get("start_line").and_then(Json::as_i64)?;
        let sc = r.get("start_col").and_then(Json::as_i64)?;
        let el = r.get("end_line").and_then(Json::as_i64)?;
        let ec = r.get("end_col").and_then(Json::as_i64)?;
        let mut fields = vec![("range", lsp_point_range(sl, sc, el, ec))];
        if let Some(p) = parent.take() {
            fields.push(("parent", p));
        }
        parent = Some(Json::obj(fields));
    }
    parent
}

fn worker_entry_range(entry: &Json) -> Option<Json> {
    let line0 = entry
        .get("line")
        .and_then(Json::as_i64)?
        .saturating_sub(1)
        .max(0);
    let col0 = entry
        .get("col")
        .and_then(Json::as_i64)?
        .saturating_sub(1)
        .max(0);
    let span_len = entry
        .get("name")
        .or_else(|| entry.get("interface"))
        .and_then(Json::as_str)
        .map_or(1i64, |s| s.chars().count().max(1) as i64);
    Some(lsp_point_range(
        line0,
        col0,
        line0,
        col0.saturating_add(span_len),
    ))
}

fn worker_location_to_lsp(uri: &str, entry: &Json) -> Option<Json> {
    let range = worker_entry_range(entry)?;
    Some(Json::obj([("uri", Json::s(uri)), ("range", range)]))
}

fn worker_call_hierarchy_item_to_lsp(uri: &str, entry: &Json) -> Option<Json> {
    let name = sanitize_worker_text(entry.get("name").and_then(Json::as_str)?);
    let range = worker_entry_range(entry)?;
    Some(Json::obj([
        ("name", Json::s(name)),
        ("kind", Json::Number(12)),
        ("uri", Json::s(uri)),
        ("range", range.clone()),
        ("selectionRange", range),
    ]))
}

fn extract_call_hierarchy_item_loc(item: &Json) -> Option<(String, u32, u32)> {
    let uri = item.get("uri").and_then(Json::as_str)?.to_owned();
    let start = item
        .get("selectionRange")
        .and_then(|r| r.get("start"))
        .or_else(|| item.get("range").and_then(|r| r.get("start")))?;
    let line = u32::try_from(start.get("line").and_then(Json::as_i64)?.max(0)).ok()?;
    let col = u32::try_from(start.get("character").and_then(Json::as_i64)?.max(0)).ok()?;
    Some((uri, line, col))
}

fn worker_incoming_calls_to_lsp(uri: &str, envelope: &Json) -> Option<Json> {
    let arr = envelope
        .get("payload")
        .and_then(|p| p.get("incoming"))
        .and_then(Json::as_array)?;
    let calls: Vec<Json> = arr
        .iter()
        .take(MAX_WORKER_ITEMS)
        .filter_map(|entry| {
            let from = worker_call_hierarchy_item_to_lsp(uri, entry)?;
            let range = worker_entry_range(entry)?;
            Some(Json::obj([
                ("from", from),
                ("fromRanges", Json::Array(vec![range])),
            ]))
        })
        .collect();
    Some(Json::Array(calls))
}

fn worker_outgoing_calls_to_lsp(uri: &str, envelope: &Json) -> Option<Json> {
    let arr = envelope
        .get("payload")
        .and_then(|p| p.get("outgoing"))
        .and_then(Json::as_array)?;
    let calls: Vec<Json> = arr
        .iter()
        .take(MAX_WORKER_ITEMS)
        .filter_map(|entry| {
            let to = worker_call_hierarchy_item_to_lsp(uri, entry)?;
            let range = worker_entry_range(entry)?;
            Some(Json::obj([
                ("to", to),
                ("fromRanges", Json::Array(vec![range])),
            ]))
        })
        .collect();
    Some(Json::Array(calls))
}

fn worker_references_to_lsp(uri: &str, envelope: &Json) -> Option<Json> {
    let locs: Vec<Json> = envelope
        .get("payload")
        .and_then(|p| p.get("locations"))
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .take(MAX_WORKER_ITEMS)
                .filter_map(|e| {
                    let sl = e
                        .get("line")
                        .and_then(Json::as_i64)?
                        .saturating_sub(1)
                        .max(0);
                    let sc = e
                        .get("col")
                        .and_then(Json::as_i64)?
                        .saturating_sub(1)
                        .max(0);
                    let ec = e
                        .get("end_col")
                        .and_then(Json::as_i64)
                        .map(|c| c.saturating_sub(1).max(sc))
                        .unwrap_or(sc);
                    Some(Json::obj([
                        ("uri", Json::s(uri)),
                        (
                            "range",
                            Json::obj([
                                (
                                    "start",
                                    Json::obj([
                                        ("line", Json::Number(sl)),
                                        ("character", Json::Number(sc)),
                                    ]),
                                ),
                                (
                                    "end",
                                    Json::obj([
                                        ("line", Json::Number(sl)),
                                        ("character", Json::Number(ec)),
                                    ]),
                                ),
                            ]),
                        ),
                    ]))
                })
                .collect()
        })
        .unwrap_or_default();
    if locs.is_empty() {
        None
    } else {
        Some(Json::Array(locs))
    }
}

fn worker_signature_help_to_lsp(envelope: &Json) -> Option<Json> {
    let sig = envelope.get("payload").and_then(|p| p.get("signature"))?;
    let label = sanitize_worker_text(sig.get("label").and_then(Json::as_str)?);
    let params_json: Vec<Json> = sig
        .get("parameters")
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .take(MAX_WORKER_ITEMS)
                .filter_map(Json::as_str)
                .map(|s| Json::obj([("label", Json::s(sanitize_worker_text(s)))]))
                .collect()
        })
        .unwrap_or_default();
    let active = sig
        .get("active_parameter")
        .and_then(Json::as_i64)
        .unwrap_or(0)
        .max(0);
    Some(Json::obj([
        (
            "signatures",
            Json::Array(vec![Json::obj([
                ("label", Json::s(label)),
                ("parameters", Json::Array(params_json)),
            ])]),
        ),
        ("activeSignature", Json::Number(0)),
        ("activeParameter", Json::Number(active)),
    ]))
}

fn worker_code_actions_to_lsp(uri: &str, sl: u32, el: u32, envelope: &Json) -> Option<Json> {
    let actions: Vec<Json> = envelope
        .get("payload")
        .and_then(|p| p.get("actions"))
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .take(MAX_WORKER_ITEMS)
                .filter_map(|a| {
                    let item_line = u32::try_from(
                        a.get("line")
                            .and_then(Json::as_i64)?
                            .saturating_sub(1)
                            .max(0),
                    )
                    .ok()?;
                    if item_line < sl || item_line > el.saturating_add(1) {
                        return None;
                    }
                    let title = sanitize_worker_text(a.get("title").and_then(Json::as_str)?);
                    let is_pref = a
                        .get("is_preferred")
                        .and_then(Json::as_bool)
                        .unwrap_or(false);
                    let sl0 = a
                        .get("start_line")
                        .and_then(Json::as_i64)?
                        .saturating_sub(1)
                        .max(0);
                    let sc0 = a
                        .get("start_col")
                        .and_then(Json::as_i64)?
                        .saturating_sub(1)
                        .max(0);
                    let el0 = a
                        .get("end_line")
                        .and_then(Json::as_i64)?
                        .saturating_sub(1)
                        .max(0);
                    let ec0 = a
                        .get("end_col")
                        .and_then(Json::as_i64)?
                        .saturating_sub(1)
                        .max(0);
                    if el0 < sl0 || (el0 == sl0 && ec0 < sc0) {
                        return None;
                    }
                    let rep = a.get("replacement").and_then(Json::as_str).unwrap_or("");
                    if rep.len() > MAX_DOCUMENT_BYTES {
                        return None;
                    }
                    let edit = Json::obj([
                        (
                            "range",
                            Json::obj([
                                (
                                    "start",
                                    Json::obj([
                                        ("line", Json::Number(sl0)),
                                        ("character", Json::Number(sc0)),
                                    ]),
                                ),
                                (
                                    "end",
                                    Json::obj([
                                        ("line", Json::Number(el0)),
                                        ("character", Json::Number(ec0)),
                                    ]),
                                ),
                            ]),
                        ),
                        ("newText", Json::s(rep)),
                    ]);
                    let mut changes = BTreeMap::new();
                    changes.insert(uri.to_owned(), Json::Array(vec![edit]));
                    Some(Json::obj([
                        ("title", Json::s(title)),
                        ("kind", Json::s("quickfix")),
                        ("isPreferred", Json::Bool(is_pref)),
                        ("edit", Json::obj([("changes", Json::Object(changes))])),
                    ]))
                })
                .collect()
        })
        .unwrap_or_default();
    if actions.is_empty() {
        None
    } else {
        Some(Json::Array(actions))
    }
}

fn worker_completion_to_lsp(uri: &str, envelope: &Json) -> Json {
    let items: Vec<Json> = envelope
        .get("payload")
        .and_then(|p| p.get("items"))
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .take(MAX_WORKER_ITEMS)
                .filter_map(|it| {
                    let label = sanitize_worker_text(it.get("label").and_then(Json::as_str)?);
                    let kind = match it.get("kind") {
                        None | Some(Json::Null) => 14,
                        Some(v) => {
                            let k = v.as_i64()?;
                            if !(1..=25).contains(&k) {
                                return None;
                            }
                            k
                        }
                    };
                    let detail =
                        sanitize_worker_text(it.get("detail").and_then(Json::as_str).unwrap_or(""));
                    Some(Json::obj([
                        ("label", Json::s(label)),
                        ("kind", Json::Number(kind)),
                        ("detail", Json::s(detail)),
                        ("data", Json::obj([("uri", Json::s(uri))])),
                    ]))
                })
                .collect()
        })
        .unwrap_or_default();
    Json::Array(items)
}

impl LspServer {
    fn sync_worker_overlay(&mut self, path: &str, version: i64, text: &str) -> Option<Json> {
        let worker = self.worker.as_mut()?;
        match worker.overlay_update(path, version.max(0) as u64, text) {
            Ok(resp) => {
                if worker.is_degraded() {
                    Some(degraded_lsp_diagnostics())
                } else {
                    Some(worker_diags_to_lsp(&resp))
                }
            }
            Err(_) => Some(degraded_lsp_diagnostics()),
        }
    }

    fn pull_worker_diagnostics(&mut self, path: &str, version: u64) -> Option<Json> {
        let worker = self.worker.as_mut()?;
        if worker.is_degraded() {
            return Some(degraded_lsp_diagnostics());
        }
        match worker.lsp_query("diagnostics", path, 0, 0, Some(version)) {
            Ok(_) if worker.is_degraded() => Some(degraded_lsp_diagnostics()),
            Ok(resp) if resp.get("ok").and_then(Json::as_bool) == Some(true) => {
                Some(worker_diags_to_lsp(&resp))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LspServer, MAX_CONTENT_CHANGES_PER_NOTIFICATION, MAX_DOCUMENT_BYTES,
        MAX_GRAPH_SUMMARY_COUNT, MAX_GRAPH_SUMMARY_ERROR_BYTES,
        MAX_GRAPH_SUMMARY_WIT_CONTRACT_BYTES, MAX_OPEN_DOCUMENTS, MAX_URI_BYTES, fit_message_limit,
        is_invisible_or_control, is_nonzero_lower_hex_64, sanitize_graph_summary_error,
        worker_graph_summary_to_lsp,
    };
    use crate::json::{self, Json};
    use crate::transport::MAX_LSP_MESSAGE_BYTES;

    #[test]
    fn message_within_limit_is_unchanged() {
        let msg = r#"{"jsonrpc":"2.0","id":1,"result":null}"#.to_owned();
        assert_eq!(
            fit_message_limit(msg.clone(), Some(&Json::Number(1))),
            Some(msg)
        );
    }

    #[test]
    fn oversized_reply_becomes_internal_error_for_same_id() -> Result<(), String> {
        let big = "x".repeat(MAX_LSP_MESSAGE_BYTES + 1);
        let out = fit_message_limit(big, Some(&Json::Number(7))).ok_or("reply dropped")?;
        let parsed = json::parse_json(&out)?;
        assert_eq!(parsed.get("id").and_then(Json::as_i64), Some(7));
        assert_eq!(
            parsed
                .get("error")
                .and_then(|e| e.get("code"))
                .and_then(Json::as_i64),
            Some(-32603)
        );
        Ok(())
    }

    #[test]
    fn oversized_notification_is_dropped() {
        let big = "x".repeat(MAX_LSP_MESSAGE_BYTES + 1);
        assert_eq!(fit_message_limit(big, None), None);
    }

    #[test]
    fn oversized_reply_with_oversized_id_is_dropped() {
        let big = "x".repeat(MAX_LSP_MESSAGE_BYTES + 1);
        let id = Json::s("i".repeat(MAX_LSP_MESSAGE_BYTES));
        assert_eq!(fit_message_limit(big, Some(&id)), None);
    }

    #[test]
    fn did_open_enforces_open_document_cap_and_allows_updates() {
        let mut srv = LspServer::default();
        for i in 0..MAX_OPEN_DOCUMENTS {
            let msg = format!(
                r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///d{i}.sn","version":1,"text":"pub fn f() -> U64 ! {{}} {{ 1 }}"}}}}}}"#
            );
            assert!(!srv.handle_message(&msg).is_empty());
        }
        assert_eq!(srv.docs.len(), MAX_OPEN_DOCUMENTS);
        let overflow = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///overflow.sn","version":1,"text":"pub fn f() -> U64 ! {} { 1 }"}}}"#;
        assert!(srv.handle_message(overflow).is_empty());
        assert_eq!(srv.docs.len(), MAX_OPEN_DOCUMENTS);
        assert!(!srv.docs.contains_key("file:///overflow.sn"));

        let update_existing = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///d0.sn","version":2,"text":"pub fn f() -> U64 ! {} { 2 }"}}}"#;
        assert!(!srv.handle_message(update_existing).is_empty());
        assert_eq!(srv.docs.len(), MAX_OPEN_DOCUMENTS);
    }

    #[test]
    fn did_change_rejects_buffer_growth_past_document_cap() {
        let mut srv = LspServer::default();
        let half = "a".repeat((MAX_DOCUMENT_BYTES / 2) + 16);
        let open = format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///grow.sn","version":1,"text":"{half}"}}}}}}"#
        );
        assert!(!srv.handle_message(&open).is_empty());
        let grow = format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"file:///grow.sn","version":2}},"contentChanges":[{{"range":{{"start":{{"line":0,"character":0}},"end":{{"line":0,"character":0}}}},"text":"{half}"}}]}}}}"#
        );
        assert!(srv.handle_message(&grow).is_empty());
        assert_eq!(
            srv.docs.get("file:///grow.sn").map(|d| d.text.len()),
            Some(half.len())
        );
    }

    #[test]
    fn rejects_invalid_uris_excessive_content_changes_bad_depot_and_post_shutdown_requests()
    -> Result<(), String> {
        let mut srv = LspServer::default();
        let init_bad = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"initializationOptions":{"depotDir":"/tmp/bad\u0000depot"}}}"#;
        let _ = srv.handle_message(init_bad);
        assert_eq!(srv.depot_dir(), None);

        let long_uri = format!("file:///{}.sn", "a".repeat(MAX_URI_BYTES));
        let open_long = format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{long_uri}","version":1,"text":"pub fn f() -> U64 ! {{}} {{ 1 }}"}}}}}}"#
        );
        assert!(srv.handle_message(&open_long).is_empty());

        let bidi_open = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///tmp/\u202Eevil.sn","version":1,"text":"pub fn f() -> U64 ! {} { 1 }"}}}"#;
        assert!(srv.handle_message(bidi_open).is_empty());

        let valid_open = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///ok.sn","version":1,"text":"pub fn f() -> U64 ! {} { 1 }"}}}"#;
        assert!(!srv.handle_message(valid_open).is_empty());

        let changes: Vec<Json> = (0..=MAX_CONTENT_CHANGES_PER_NOTIFICATION)
            .map(|_| Json::obj([("text", Json::s("pub fn f() -> U64 ! {} { 2 }"))]))
            .collect();
        let flood = json::to_json_string(&Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didChange")),
            (
                "params",
                Json::obj([
                    (
                        "textDocument",
                        Json::obj([
                            ("uri", Json::s("file:///ok.sn")),
                            ("version", Json::Number(2)),
                        ]),
                    ),
                    ("contentChanges", Json::Array(changes)),
                ]),
            ),
        ]));
        assert!(srv.handle_message(&flood).is_empty());

        let shutdown = r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#;
        let _ = srv.handle_message(shutdown);
        let after_req =
            r#"{"jsonrpc":"2.0","id":3,"method":"workspace/symbol","params":{"query":""}}"#;
        let after = srv.handle_message(after_req);
        assert_eq!(after.len(), 1);
        let parsed = json::parse_json(&after[0])?;
        assert_eq!(
            parsed
                .get("error")
                .and_then(|e| e.get("code"))
                .and_then(Json::as_i64),
            Some(-32600)
        );
        Ok(())
    }

    #[test]
    fn handle_message_rejects_non_object_json_with_invalid_request() -> Result<(), String> {
        let mut srv = LspServer::default();
        for raw in ["[]", "42", "\"hi\"", "null", "true"] {
            let out = srv.handle_message(raw);
            assert_eq!(out.len(), 1, "expected error for {raw}");
            let parsed = json::parse_json(&out[0])?;
            assert_eq!(
                parsed
                    .get("error")
                    .and_then(|e| e.get("code"))
                    .and_then(Json::as_i64),
                Some(-32600),
                "unexpected error for {raw}: {parsed:?}"
            );
        }
        assert!(
            srv.handle_message(r#"{"jsonrpc":"2.0","id":1,"result":null}"#)
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn did_change_rejects_malformed_inverted_or_incomplete_changes_without_mutation() {
        let mut srv = LspServer::default();
        let initial = "pub fn f() -> U64 ! {} { 1 }";
        let open = format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///tx.sn","version":1,"text":"{initial}"}}}}}}"#
        );
        assert!(!srv.handle_message(&open).is_empty());

        let malformed = r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///tx.sn","version":2},"contentChanges":[{"range":{"start":{"line":0}},"text":"bad"}]}}"#;
        assert!(srv.handle_message(malformed).is_empty());
        assert_eq!(
            srv.docs.get("file:///tx.sn").map(|d| d.text.as_str()),
            Some(initial)
        );

        let inverted = r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///tx.sn","version":3},"contentChanges":[{"range":{"start":{"line":0,"character":5},"end":{"line":0,"character":2}},"text":"bad"}]}}"#;
        assert!(srv.handle_message(inverted).is_empty());
        assert_eq!(
            srv.docs.get("file:///tx.sn").map(|d| d.text.as_str()),
            Some(initial)
        );

        let missing_text = r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///tx.sn","version":4},"contentChanges":[{"text":"ok"},{"range":null}]}}"#;
        assert!(srv.handle_message(missing_text).is_empty());
        assert_eq!(
            srv.docs.get("file:///tx.sn").map(|d| d.text.as_str()),
            Some(initial)
        );
    }

    #[test]
    fn rejects_percent_encoded_nul_and_bidi_uris_across_lifecycle() {
        let mut srv = LspServer::default();
        let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"rootUri":"file:///tmp/bad%00root"}}"#;
        assert!(!srv.handle_message(init).is_empty());
        assert!(srv.workspace_root.is_none());

        for uri in ["file:///tmp/bad%00.sn", "file:///tmp/%E2%80%AEevil.sn"] {
            let open = format!(
                r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","version":1,"text":"pub fn f() -> U64 ! {{}} {{ 1 }}"}}}}}}"#
            );
            assert!(srv.handle_message(&open).is_empty());
            assert!(srv.docs.is_empty());

            let close = format!(
                r#"{{"jsonrpc":"2.0","method":"textDocument/didClose","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#
            );
            assert!(srv.handle_message(&close).is_empty());

            let watched = format!(
                r#"{{"jsonrpc":"2.0","method":"workspace/didChangeWatchedFiles","params":{{"changes":[{{"uri":"{uri}","type":2}}]}}}}"#
            );
            assert!(srv.handle_message(&watched).is_empty());
        }
        assert_eq!(srv.watched_generation, 0);
    }

    #[test]
    fn worker_diags_to_lsp_scrubs_secrets_and_escapes_and_caps_count() {
        let mut diags = Vec::with_capacity(600);
        diags.push(Json::obj([
            ("code", Json::s("E001")),
            ("severity", Json::s("error")),
            ("line", Json::Number(1)),
            ("col", Json::Number(1)),
            (
                "message",
                Json::s("err SRX-PQC-\x1b[31mSK1:worker_canary_1 hdr=Bearer worker_jwt_2\u{202E}"),
            ),
        ]));
        for _ in 1..600 {
            diags.push(Json::obj([
                ("code", Json::s("E002")),
                ("severity", Json::s("warning")),
                ("line", Json::Number(2)),
                ("col", Json::Number(1)),
                ("message", Json::s("warn")),
            ]));
        }
        let env = Json::obj([("diagnostics", Json::Array(diags))]);
        let mapped = super::worker_diags_to_lsp(&env);
        let arr = mapped.as_array().unwrap_or(&[]);
        assert_eq!(arr.len(), super::MAX_WORKER_DIAGNOSTICS);
        let msg = arr[0].get("message").and_then(Json::as_str).unwrap_or("");
        assert!(msg.contains("[REDACTED:K-INV-12]"));
        assert!(!msg.contains("worker_canary_1"));
        assert!(!msg.contains("worker_jwt_2"));
        assert!(!msg.contains('\x1b'));
        assert!(!msg.contains('\u{202E}'));
    }

    #[test]
    fn worker_mappers_cap_selection_depth_calls_and_scrub_call_hierarchy_names() {
        let ranges: Vec<Json> = (0..128)
            .map(|i| {
                Json::obj([
                    ("start_line", Json::Number(0)),
                    ("start_col", Json::Number(0)),
                    ("end_line", Json::Number(i)),
                    ("end_col", Json::Number(i + 1)),
                ])
            })
            .collect();
        let sel_env = Json::obj([("payload", Json::obj([("ranges", Json::Array(ranges))]))]);
        let mut depth = 0usize;
        let mut cur = super::worker_selection_chain(&sel_env);
        while let Some(node) = cur {
            depth += 1;
            cur = node.get("parent").cloned();
        }
        assert_eq!(depth, super::MAX_WORKER_SELECTION_DEPTH);

        let dirty_name = "fn_\x1b[31mSRX-PQC-SK1:ch_canary_1\u{202E}";
        let mut entries = Vec::with_capacity(600);
        entries.push(Json::obj([
            ("name", Json::s(dirty_name)),
            ("line", Json::Number(1)),
            ("col", Json::Number(1)),
        ]));
        for i in 1..600 {
            entries.push(Json::obj([
                ("name", Json::s(format!("sym_{i}"))),
                ("line", Json::Number(i as i64 + 1)),
                ("col", Json::Number(1)),
            ]));
        }
        let in_env = Json::obj([(
            "payload",
            Json::obj([("incoming", Json::Array(entries.clone()))]),
        )]);
        let in_mapped = super::worker_incoming_calls_to_lsp("file:///a.sn", &in_env);
        let in_arr = in_mapped.as_ref().and_then(Json::as_array).unwrap_or(&[]);
        assert_eq!(in_arr.len(), super::MAX_WORKER_ITEMS);
        let from_name = in_arr[0]
            .get("from")
            .and_then(|f| f.get("name"))
            .and_then(Json::as_str)
            .unwrap_or("");
        assert!(from_name.contains("[REDACTED:K-INV-12]"));
        assert!(!from_name.contains("ch_canary_1"));
        assert!(!from_name.contains('\x1b'));
        assert!(!from_name.contains('\u{202E}'));

        let out_env = Json::obj([("payload", Json::obj([("outgoing", Json::Array(entries))]))]);
        let out_mapped = super::worker_outgoing_calls_to_lsp("file:///a.sn", &out_env);
        let out_arr = out_mapped.as_ref().and_then(Json::as_array).unwrap_or(&[]);
        assert_eq!(out_arr.len(), super::MAX_WORKER_ITEMS);
        let to_name = out_arr[0]
            .get("to")
            .and_then(|t| t.get("name"))
            .and_then(Json::as_str)
            .unwrap_or("");
        assert!(to_name.contains("[REDACTED:K-INV-12]"));
        assert!(!to_name.contains("ch_canary_1"));
        assert!(!to_name.contains('\x1b'));
        assert!(!to_name.contains('\u{202E}'));
    }

    #[test]
    fn worker_mappers_cap_refs_sighelp_completion_and_validate_code_actions() {
        let dirty = "item_\x1b[31mSRX-PQC-SK1:wq_canary_1\u{202E}";

        // references: 600 -> 512
        let locs: Vec<Json> = (0..600)
            .map(|i| {
                Json::obj([
                    ("line", Json::Number(i + 1)),
                    ("col", Json::Number(1)),
                    ("end_col", Json::Number(4)),
                ])
            })
            .collect();
        let ref_env = Json::obj([("payload", Json::obj([("locations", Json::Array(locs))]))]);
        let ref_res = super::worker_references_to_lsp("file:///a.sn", &ref_env);
        assert_eq!(
            ref_res.as_ref().and_then(Json::as_array).map(<[_]>::len),
            Some(super::MAX_WORKER_ITEMS)
        );

        // signature_help: 600 params -> 512, scrubbed param 0
        let mut params = Vec::with_capacity(600);
        params.push(Json::s(dirty));
        for i in 1..600 {
            params.push(Json::s(format!("p{i}: U64")));
        }
        let sig_env = Json::obj([(
            "payload",
            Json::obj([(
                "signature",
                Json::obj([
                    ("label", Json::s(dirty)),
                    ("parameters", Json::Array(params)),
                    ("active_parameter", Json::Number(-3)),
                ]),
            )]),
        )]);
        let sig_res = super::worker_signature_help_to_lsp(&sig_env);
        let sig_obj = sig_res
            .as_ref()
            .and_then(|v| v.get("signatures"))
            .and_then(Json::as_array)
            .and_then(|a| a.first());
        assert_eq!(
            sig_res
                .as_ref()
                .and_then(|v| v.get("activeParameter"))
                .and_then(Json::as_i64),
            Some(0)
        );
        let sig_params = sig_obj
            .and_then(|s| s.get("parameters"))
            .and_then(Json::as_array)
            .unwrap_or(&[]);
        assert_eq!(sig_params.len(), super::MAX_WORKER_ITEMS);
        let p0 = sig_params[0]
            .get("label")
            .and_then(Json::as_str)
            .unwrap_or("");
        assert!(p0.contains("[REDACTED:K-INV-12]"));
        assert!(!p0.contains("wq_canary_1"));
        assert!(!p0.contains('\x1b'));
        assert!(!p0.contains('\u{202E}'));

        // completion: 600 items -> 512, scrubbed item 0
        let mut comp_items = Vec::with_capacity(600);
        comp_items.push(Json::obj([
            ("label", Json::s(dirty)),
            ("kind", Json::Number(3)),
            ("detail", Json::s(dirty)),
        ]));
        for i in 1..600 {
            comp_items.push(Json::obj([
                ("label", Json::s(format!("c_{i}"))),
                ("kind", Json::Number(3)),
                ("detail", Json::s("fn")),
            ]));
        }
        let comp_env = Json::obj([("payload", Json::obj([("items", Json::Array(comp_items))]))]);
        let comp_res = super::worker_completion_to_lsp("file:///a.sn", &comp_env);
        let comp_arr = comp_res.as_array().unwrap_or(&[]);
        assert_eq!(comp_arr.len(), super::MAX_WORKER_ITEMS);
        let c0_label = comp_arr[0]
            .get("label")
            .and_then(Json::as_str)
            .unwrap_or("");
        assert!(c0_label.contains("[REDACTED:K-INV-12]"));
        assert!(!c0_label.contains("wq_canary_1"));
        assert!(!c0_label.contains('\x1b'));
        assert!(!c0_label.contains('\u{202E}'));

        // code_actions: invalid entries dropped, 600 valid capped to 512, title scrubbed
        let bad_wrap = Json::obj([
            ("line", Json::Number((u32::MAX as i64) + 2)),
            ("title", Json::s("wrap")),
            ("start_line", Json::Number(1)),
            ("start_col", Json::Number(1)),
            ("end_line", Json::Number(1)),
            ("end_col", Json::Number(2)),
            ("replacement", Json::s("x")),
        ]);
        let bad_inv_line = Json::obj([
            ("line", Json::Number(1)),
            ("title", Json::s("inv-line")),
            ("start_line", Json::Number(3)),
            ("start_col", Json::Number(1)),
            ("end_line", Json::Number(2)),
            ("end_col", Json::Number(1)),
            ("replacement", Json::s("x")),
        ]);
        let bad_inv_col = Json::obj([
            ("line", Json::Number(1)),
            ("title", Json::s("inv-col")),
            ("start_line", Json::Number(2)),
            ("start_col", Json::Number(5)),
            ("end_line", Json::Number(2)),
            ("end_col", Json::Number(2)),
            ("replacement", Json::s("x")),
        ]);
        let bad_huge = Json::obj([
            ("line", Json::Number(1)),
            ("title", Json::s("huge")),
            ("start_line", Json::Number(1)),
            ("start_col", Json::Number(1)),
            ("end_line", Json::Number(1)),
            ("end_col", Json::Number(2)),
            ("replacement", Json::s("x".repeat(MAX_DOCUMENT_BYTES + 1))),
        ]);
        let bad_env = Json::obj([(
            "payload",
            Json::obj([(
                "actions",
                Json::Array(vec![bad_wrap, bad_inv_line, bad_inv_col, bad_huge]),
            )]),
        )]);
        assert!(super::worker_code_actions_to_lsp("file:///a.sn", 0, 5, &bad_env).is_none());

        let mut valid_actions = Vec::with_capacity(600);
        for i in 0..600 {
            valid_actions.push(Json::obj([
                ("line", Json::Number(1)),
                (
                    "title",
                    Json::s(if i == 0 {
                        dirty.to_owned()
                    } else {
                        format!("fix_{i}")
                    }),
                ),
                ("start_line", Json::Number(1)),
                ("start_col", Json::Number(1)),
                ("end_line", Json::Number(1)),
                ("end_col", Json::Number(2)),
                ("replacement", Json::s("let ")),
            ]));
        }
        let act_env = Json::obj([(
            "payload",
            Json::obj([("actions", Json::Array(valid_actions))]),
        )]);
        let act_res = super::worker_code_actions_to_lsp("file:///a.sn", 0, 5, &act_env);
        let act_arr = act_res.as_ref().and_then(Json::as_array).unwrap_or(&[]);
        assert_eq!(act_arr.len(), super::MAX_WORKER_ITEMS);
        let t0 = act_arr[0].get("title").and_then(Json::as_str).unwrap_or("");
        assert!(t0.contains("[REDACTED:K-INV-12]"));
        assert!(!t0.contains("wq_canary_1"));
        assert!(!t0.contains('\x1b'));
        assert!(!t0.contains('\u{202E}'));
    }

    #[test]
    fn rename_command_errors_and_linked_editing_pattern_are_bounded_and_scrubbed() {
        assert!(super::is_valid_worker_rename_ident(
            &"a".repeat(super::MAX_WORKER_RENAME_IDENT_BYTES)
        ));
        assert!(!super::is_valid_worker_rename_ident(
            &"a".repeat(super::MAX_WORKER_RENAME_IDENT_BYTES + 1)
        ));

        let mut srv = LspServer::default();
        let dirty_ident_json = crate::json::to_json_string(&Json::s(format!(
            "bad_\u{202E}SRX-PQC-\x1b[31mSK1:rename_canary_1_{}",
            "z".repeat(300)
        )));
        let rename_req = format!(
            r#"{{"jsonrpc":"2.0","id":10,"method":"textDocument/rename","params":{{"textDocument":{{"uri":"file:///a.sn"}},"position":{{"line":0,"character":0}},"newName":{dirty_ident_json}}}}}"#
        );
        let rename_out = srv.handle_message(&rename_req);
        let rename_err = rename_out
            .first()
            .and_then(|s| crate::json::parse_json(s).ok())
            .and_then(|v| {
                v.get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(Json::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        assert!(rename_err.contains("[REDACTED:K-INV-12]"), "{rename_err}");
        assert!(!rename_err.contains("rename_canary_1"), "{rename_err}");
        assert!(!rename_err.contains('\x1b'));
        assert!(!rename_err.contains('\u{202E}'));
        assert!(rename_err.len() <= 200, "{rename_err}");

        let cmd_json =
            crate::json::to_json_string(&Json::s("bad.\x1b[31mSRX-PQC-SK1:cmd_canary_2"));
        let cmd_req = format!(
            r#"{{"jsonrpc":"2.0","id":11,"method":"workspace/executeCommand","params":{{"command":{cmd_json}}}}}"#
        );
        let cmd_out = srv.handle_message(&cmd_req);
        let cmd_err = cmd_out
            .first()
            .and_then(|s| crate::json::parse_json(s).ok())
            .and_then(|v| {
                v.get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(Json::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        assert!(cmd_err.contains("[REDACTED:K-INV-12]"), "{cmd_err}");
        assert!(!cmd_err.contains("cmd_canary_2"), "{cmd_err}");
        assert!(!cmd_err.contains('\x1b'));

        let ranges: Vec<Json> = (0..100)
            .map(|i| {
                Json::obj([
                    ("line", Json::Number(i + 1)),
                    ("col", Json::Number(1)),
                    ("end_col", Json::Number(3)),
                ])
            })
            .collect();
        let dirty_env = Json::obj([(
            "payload",
            Json::obj([(
                "linked",
                Json::obj([
                    ("ranges", Json::Array(ranges.clone())),
                    (
                        "word_pattern",
                        Json::s("SRX-PQC-\x1b[31mSK1:pat_canary_3\u{202E}"),
                    ),
                ]),
            )]),
        )]);
        let mapped = super::worker_linked_editing_to_lsp(&dirty_env);
        assert_eq!(
            mapped
                .as_ref()
                .and_then(|v| v.get("ranges"))
                .and_then(Json::as_array)
                .map(<[_]>::len),
            Some(super::MAX_WORKER_LINKED_RANGES)
        );
        let pat = mapped
            .as_ref()
            .and_then(|v| v.get("wordPattern"))
            .and_then(Json::as_str)
            .unwrap_or("");
        assert!(pat.contains("[REDACTED:K-INV-12]"), "{pat}");
        assert!(!pat.contains("pat_canary_3"));
        assert!(!pat.contains('\x1b'));
        assert!(!pat.contains('\u{202E}'));

        let huge_env = Json::obj([(
            "payload",
            Json::obj([(
                "linked",
                Json::obj([
                    ("ranges", Json::Array(ranges)),
                    (
                        "word_pattern",
                        Json::s("x".repeat(super::MAX_WORKER_WORD_PATTERN_BYTES + 1)),
                    ),
                ]),
            )]),
        )]);
        let mapped_huge = super::worker_linked_editing_to_lsp(&huge_env);
        assert_eq!(
            mapped_huge
                .as_ref()
                .and_then(|v| v.get("wordPattern"))
                .and_then(Json::as_str),
            Some("[A-Za-z_][A-Za-z0-9_]*")
        );
    }

    #[test]
    fn worker_ext_adapters_validate_allowlists_symbol_kinds_codes_and_token_legend() {
        let bad_tok_type = Json::obj([(
            "payload",
            Json::obj([(
                "data",
                Json::Array(vec![
                    Json::Number(0),
                    Json::Number(0),
                    Json::Number(3),
                    Json::Number(99),
                    Json::Number(0),
                ]),
            )]),
        )]);
        assert!(super::worker_semantic_tokens_raw(&bad_tok_type).is_none());

        let bad_tok_mod = Json::obj([(
            "payload",
            Json::obj([(
                "data",
                Json::Array(vec![
                    Json::Number(0),
                    Json::Number(0),
                    Json::Number(3),
                    Json::Number(0),
                    Json::Number(0x10),
                ]),
            )]),
        )]);
        assert!(super::worker_semantic_tokens_raw(&bad_tok_mod).is_none());

        let lenses = Json::obj([(
            "payload",
            Json::obj([(
                "lenses",
                Json::Array(vec![
                    Json::obj([
                        ("line", Json::Number(1)),
                        ("col", Json::Number(1)),
                        ("end_col", Json::Number(5)),
                        ("title", Json::s("1 reference")),
                        ("command", Json::s("evil.exec\x1b[31m")),
                    ]),
                    Json::obj([
                        ("line", Json::Number(2)),
                        ("col", Json::Number(1)),
                        ("end_col", Json::Number(5)),
                        ("title", Json::s("2 references")),
                        ("command", Json::s("shulni.showReferences")),
                    ]),
                ]),
            )]),
        )]);
        let mapped_lenses = super::worker_code_lens_to_lsp("file:///a.sn", &lenses);
        assert_eq!(mapped_lenses.as_array().map(<[_]>::len), Some(1));

        let monikers = Json::obj([(
            "payload",
            Json::obj([(
                "monikers",
                Json::Array(vec![
                    Json::obj([
                        ("scheme", Json::s("file\u{202E}")),
                        ("identifier", Json::s("x")),
                    ]),
                    Json::obj([
                        ("scheme", Json::s("shulni")),
                        ("identifier", Json::s("x")),
                        ("unique", Json::s("evil")),
                    ]),
                    Json::obj([
                        ("scheme", Json::s("shulni")),
                        ("identifier", Json::s("x")),
                        ("kind", Json::s("evil")),
                    ]),
                    Json::obj([
                        ("scheme", Json::s("shulni")),
                        ("identifier", Json::s("mod::sym")),
                        ("unique", Json::s("workspace")),
                        ("kind", Json::s("export")),
                    ]),
                ]),
            )]),
        )]);
        let mapped_monikers = super::worker_monikers_to_lsp(&monikers);
        assert_eq!(mapped_monikers.as_array().map(<[_]>::len), Some(1));

        let bad_th = Json::obj([
            ("name", Json::s("Widget")),
            ("kind", Json::Number(999)),
            ("line", Json::Number(1)),
            ("col", Json::Number(1)),
        ]);
        assert!(super::worker_type_hierarchy_item_to_lsp("file:///a.sn", &bad_th).is_none());

        let comp = Json::obj([(
            "payload",
            Json::obj([(
                "items",
                Json::Array(vec![
                    Json::obj([("label", Json::s("bad")), ("kind", Json::Number(99))]),
                    Json::obj([("label", Json::s("ok")), ("kind", Json::Number(14))]),
                ]),
            )]),
        )]);
        assert_eq!(
            super::worker_completion_to_lsp("file:///a.sn", &comp)
                .as_array()
                .map(<[_]>::len),
            Some(1)
        );

        let diags = Json::obj([(
            "diagnostics",
            Json::Array(vec![
                Json::obj([
                    (
                        "code",
                        Json::s("SRX-PQC-\x1b[31mSK1:diag_code_canary\u{202E}"),
                    ),
                    ("severity", Json::s("error")),
                    ("line", Json::Number(1)),
                    ("col", Json::Number(1)),
                    ("message", Json::s("err")),
                ]),
                Json::obj([
                    ("code", Json::s("\x1b[31m")),
                    ("severity", Json::s("warning")),
                    ("line", Json::Number(2)),
                    ("col", Json::Number(1)),
                    ("message", Json::s("warn")),
                ]),
            ]),
        )]);
        let mapped_diags = super::worker_diags_to_lsp(&diags);
        let d_arr = mapped_diags.as_array().unwrap_or(&[]);
        assert_eq!(d_arr.len(), 2);
        let first_code = d_arr[0].get("code").and_then(Json::as_str).unwrap_or("");
        assert!(first_code.contains("[REDACTED:K-INV-12]"), "{first_code}");
        assert!(!first_code.contains("diag_code_canary"));
        assert!(!first_code.contains('\x1b'));
        assert!(!first_code.contains('\u{202E}'));
        assert_eq!(d_arr[1].get("code").and_then(Json::as_str), Some("SN_ERR"));
    }

    #[test]
    fn worker_on_type_newline_and_organize_imports_helpers_are_safe() {
        let doc = crate::analysis::analyze_document_with_overlays(
            "file:///indent.sn",
            1,
            "pub fn f() -> U32 ! {} {\n    let s: Str = \"{{{\"; // }}}\n    let x: U32 = 1;\n}\n"
                .to_owned(),
            crate::profile::LspProfile::HostOsSlab,
            None,
            &std::collections::BTreeMap::new(),
        );
        let edits = super::worker_on_type_newline_json(&doc, 2);
        assert_eq!(edits.as_array().map(<[_]>::len), Some(0));

        let unindented = crate::analysis::analyze_document_with_overlays(
            "file:///indent2.sn",
            1,
            "pub fn f() -> U32 ! {} {\nlet s: Str = \"{\"; // }\n}\n".to_owned(),
            crate::profile::LspProfile::HostOsSlab,
            None,
            &std::collections::BTreeMap::new(),
        );
        let add_indent = super::worker_on_type_newline_json(&unindented, 1);
        let arr = add_indent.as_array().unwrap_or(&[]);
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0].get("newText").and_then(Json::as_str), Some("    "));

        let inverted = Json::obj([(
            "payload",
            Json::obj([(
                "edit",
                Json::obj([
                    ("start_line", Json::Number(2)),
                    ("start_col", Json::Number(0)),
                    ("end_line", Json::Number(1)),
                    ("end_col", Json::Number(5)),
                    ("new_text", Json::s("use a::b")),
                ]),
            )]),
        )]);
        assert!(super::worker_organize_imports_edit_to_lsp(&inverted).is_none());

        let dirty = Json::obj([(
            "payload",
            Json::obj([(
                "edit",
                Json::obj([
                    ("start_line", Json::Number(0)),
                    ("start_col", Json::Number(0)),
                    ("end_line", Json::Number(1)),
                    ("end_col", Json::Number(10)),
                    (
                        "new_text",
                        Json::s("use pkg::a\nuse pkg::b // SRX-PQC-SK1:org_canary"),
                    ),
                ]),
            )]),
        )]);
        let mapped = super::worker_organize_imports_edit_to_lsp(&dirty);
        let txt = mapped
            .as_ref()
            .and_then(|e| e.get("newText"))
            .and_then(Json::as_str)
            .unwrap_or("");
        assert!(txt.contains('\n'), "expected preserved newline: {txt:?}");
        assert!(txt.contains("[REDACTED:K-INV-12]"), "{txt:?}");
        assert!(!txt.contains("org_canary"));
    }

    #[test]
    fn worker_wave_ao_helpers_validate_segments_symbol_kinds_and_lens_data_kind() {
        assert!(!super::worker_path_matches_module_segments(
            std::path::Path::new("/home/alice/src/helper.sn"),
            &["a", "helper", "f"],
        ));
        assert!(!super::worker_path_matches_module_segments(
            std::path::Path::new("/virtual/pkg/helper.sn"),
            &["..", "helper", "f"],
        ));
        let deep_segs: Vec<&str> = (0..33).map(|_| "pkg").collect();
        assert!(!super::worker_path_matches_module_segments(
            std::path::Path::new("/virtual/pkg/pkg.sn"),
            &deep_segs,
        ));
        assert!(super::worker_path_matches_module_segments(
            std::path::Path::new("/virtual/pkg/helper.sn"),
            &["pkg", "helper", "f"],
        ));
        assert!(super::worker_path_matches_module_segments(
            std::path::Path::new("/virtual/my-pkg/helper.sn"),
            &["my_pkg", "helper", "f"],
        ));

        let syms = Json::obj([(
            "payload",
            Json::obj([(
                "symbols",
                Json::Array(vec![
                    Json::obj([("name", Json::s("")), ("kind", Json::Number(12))]),
                    Json::obj([("name", Json::s("bad0")), ("kind", Json::Number(0))]),
                    Json::obj([("name", Json::s("bad999")), ("kind", Json::Number(999))]),
                    Json::obj([("name", Json::s("good")), ("kind", Json::Number(12))]),
                ]),
            )]),
        )]);
        let mapped_syms = super::worker_doc_symbols_to_items(&syms);
        assert_eq!(mapped_syms.len(), 1);
        assert_eq!(mapped_syms[0].0, "good");

        let lenses = Json::obj([(
            "payload",
            Json::obj([(
                "lenses",
                Json::Array(vec![
                    Json::obj([
                        ("line", Json::Number(1)),
                        ("col", Json::Number(1)),
                        ("end_col", Json::Number(5)),
                        ("title", Json::s("1 reference")),
                        ("name", Json::s("f1")),
                        ("kind", Json::s("evil")),
                    ]),
                    Json::obj([
                        ("line", Json::Number(2)),
                        ("col", Json::Number(1)),
                        ("end_col", Json::Number(5)),
                        ("title", Json::s("1 reference")),
                        ("name", Json::s("f2")),
                        ("kind", Json::s("callers")),
                    ]),
                    Json::obj([
                        ("line", Json::Number(3)),
                        ("col", Json::Number(1)),
                        ("end_col", Json::Number(5)),
                        ("title", Json::s("1 implementation")),
                        ("name", Json::s("f3")),
                        ("kind", Json::s("implementations")),
                    ]),
                    Json::obj([
                        ("line", Json::Number(4)),
                        ("col", Json::Number(1)),
                        ("end_col", Json::Number(5)),
                        ("title", Json::s("2 references")),
                        ("name", Json::s("f4")),
                        ("kind", Json::s("references")),
                    ]),
                ]),
            )]),
        )]);
        let mapped_lenses = super::worker_code_lens_to_lsp("file:///a.sn", &lenses);
        assert_eq!(mapped_lenses.as_array().map(<[_]>::len), Some(3));
    }

    #[test]
    fn initialize_resets_workspace_folders_and_file_ops_handle_self_overwrite_and_chained_renames()
    -> Result<(), String> {
        let mut srv = LspServer::default();
        let init_with = |uri: &str| {
            format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"workspaceFolders":[{{"uri":"{uri}","name":"ws"}}]}}}}"#
            )
        };
        assert!(!srv.handle_message(&init_with("file:///tmp/ws1")).is_empty());
        assert_eq!(srv.workspace_folders().len(), 1);
        assert!(!srv.handle_message(&init_with("file:///tmp/ws2")).is_empty());
        assert_eq!(srv.workspace_folders().len(), 1);

        let a_src = "pub fn from_a() -> U32 ! {} { 1 }";
        let b_src = "pub fn from_b() -> U32 ! {} { 2 }";
        for (uri, src) in [("file:///tmp/a.sn", a_src), ("file:///tmp/b.sn", b_src)] {
            let open = format!(
                r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","version":1,"text":"{src}"}}}}}}"#
            );
            assert!(!srv.handle_message(&open).is_empty());
        }

        // Self-rename must not clear or drop open buffer.
        let self_ren = r#"{"jsonrpc":"2.0","method":"workspace/didRenameFiles","params":{"files":[{"oldUri":"file:///tmp/a.sn","newUri":"file:///tmp/a.sn"}]}}"#;
        assert!(srv.handle_message(self_ren).is_empty());
        assert_eq!(
            srv.docs.get("file:///tmp/a.sn").map(|d| d.text.as_str()),
            Some(a_src)
        );

        // Overwrite + chained rename (a.sn -> b.sn, b.sn -> c.sn) moves a's text to c.sn cleanly.
        let chain_ren = r#"{"jsonrpc":"2.0","method":"workspace/didRenameFiles","params":{"files":[{"oldUri":"file:///tmp/a.sn","newUri":"file:///tmp/b.sn"},{"oldUri":"file:///tmp/b.sn","newUri":"file:///tmp/c.sn"}]}}"#;
        let ren_out = srv.handle_message(chain_ren);
        assert!(!ren_out.is_empty());
        assert!(!srv.docs.contains_key("file:///tmp/a.sn"));
        assert!(!srv.docs.contains_key("file:///tmp/b.sn"));
        assert_eq!(
            srv.docs.get("file:///tmp/c.sn").map(|d| d.text.as_str()),
            Some(a_src)
        );

        // Normalized-path URI variant in didDeleteFiles closes `file:///tmp/c.sn`.
        let del_variant = r#"{"jsonrpc":"2.0","method":"workspace/didDeleteFiles","params":{"files":[{"uri":"file:///tmp/sub/../c.sn"}]}}"#;
        let del_out = srv.handle_message(del_variant);
        assert!(del_out.iter().any(|m| {
            json::parse_json(m).ok().is_some_and(|p| {
                p.get("params")
                    .and_then(|q| q.get("uri"))
                    .and_then(Json::as_str)
                    == Some("file:///tmp/c.sn")
            })
        }));
        assert!(!srv.docs.contains_key("file:///tmp/c.sn"));
        Ok(())
    }

    #[test]
    fn worker_graph_summary_validates_schema_scrubs_errors_and_drops_extra_keys() {
        let valid_hash = "a".repeat(64);
        assert!(is_nonzero_lower_hex_64(&valid_hash));
        let ok_with_modules = Json::obj([(
            "payload",
            Json::obj([
                ("kind", Json::s("graph_summary")),
                ("root_blake3", Json::s(&valid_hash)),
                ("node_count", Json::Number(7)),
                ("modules", Json::Number(2)),
                ("wit_contract", Json::s("sharbh:core@2.0.0")),
                ("extra", Json::s("injected")),
            ]),
        )]);
        let mapped = worker_graph_summary_to_lsp(&ok_with_modules);
        assert_eq!(
            mapped,
            Some(Json::obj([
                ("kind", Json::s("graph_summary")),
                ("root_blake3", Json::s(&valid_hash)),
                ("node_count", Json::Number(7)),
                ("modules", Json::Number(2)),
                ("wit_contract", Json::s("sharbh:core@2.0.0")),
            ]))
        );

        let ok_no_modules = Json::obj([(
            "payload",
            Json::obj([
                ("root_blake3", Json::s(&valid_hash)),
                ("node_count", Json::Number(0)),
                ("wit_contract", Json::s("sharbh:core@2.0.0")),
            ]),
        )]);
        assert_eq!(
            worker_graph_summary_to_lsp(&ok_no_modules)
                .as_ref()
                .and_then(|v| v.get("modules")),
            None
        );

        let bad_cases = [
            Json::obj([("payload", Json::s("not-an-object"))]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("kind", Json::s("wrong_kind")),
                    ("root_blake3", Json::s(&valid_hash)),
                    ("node_count", Json::Number(1)),
                    ("wit_contract", Json::s("sharbh:core@2.0.0")),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("root_blake3", Json::s("A".repeat(64))),
                    ("node_count", Json::Number(1)),
                    ("wit_contract", Json::s("sharbh:core@2.0.0")),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("root_blake3", Json::s("abcd")),
                    ("node_count", Json::Number(1)),
                    ("wit_contract", Json::s("sharbh:core@2.0.0")),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("root_blake3", Json::s("0".repeat(64))),
                    ("node_count", Json::Number(1)),
                    ("wit_contract", Json::s("sharbh:core@2.0.0")),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("root_blake3", Json::s(&valid_hash)),
                    ("node_count", Json::Number(-1)),
                    ("wit_contract", Json::s("sharbh:core@2.0.0")),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("root_blake3", Json::s(&valid_hash)),
                    ("node_count", Json::Number(MAX_GRAPH_SUMMARY_COUNT + 1)),
                    ("wit_contract", Json::s("sharbh:core@2.0.0")),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("root_blake3", Json::s(&valid_hash)),
                    ("node_count", Json::Number(1)),
                    ("modules", Json::Number(-1)),
                    ("wit_contract", Json::s("sharbh:core@2.0.0")),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("root_blake3", Json::s(&valid_hash)),
                    ("node_count", Json::Number(1)),
                    ("modules", Json::s("two")),
                    ("wit_contract", Json::s("sharbh:core@2.0.0")),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("root_blake3", Json::s(&valid_hash)),
                    ("node_count", Json::Number(1)),
                    ("wit_contract", Json::s("sharbh:core@2.0.0\x1b[31m")),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("root_blake3", Json::s(&valid_hash)),
                    ("node_count", Json::Number(1)),
                    ("wit_contract", Json::s("sk_live_secret123456")),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("root_blake3", Json::s(&valid_hash)),
                    ("node_count", Json::Number(1)),
                    (
                        "wit_contract",
                        Json::s("a".repeat(MAX_GRAPH_SUMMARY_WIT_CONTRACT_BYTES + 1)),
                    ),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("root_blake3", Json::s(&valid_hash)),
                    ("error", Json::s("conflict")),
                ]),
            )]),
            Json::obj([(
                "payload",
                Json::obj([
                    ("error", Json::s("boom")),
                    ("wit_contract", Json::s("bad wit!")),
                ]),
            )]),
        ];
        for case in bad_cases {
            assert_eq!(worker_graph_summary_to_lsp(&case), None);
        }

        let err_env = Json::obj([(
            "payload",
            Json::obj([
                ("kind", Json::s("graph_summary")),
                (
                    "error",
                    Json::s("bad\x1b[31m tok=SRX-PQC-\x1b(BSK1:canary99\x07\nend"),
                ),
                ("wit_contract", Json::s("sharbh:core@2.0.0")),
                ("extra", Json::s("drop")),
            ]),
        )]);
        let err_mapped = worker_graph_summary_to_lsp(&err_env);
        let err_text = err_mapped
            .as_ref()
            .and_then(|v| v.get("error"))
            .and_then(Json::as_str)
            .unwrap_or("");
        assert!(err_text.contains("[REDACTED:K-INV-12]"));
        assert!(!err_text.contains("canary99"));
        assert!(!err_text.contains('\x1b'));
        assert!(!err_text.contains('\x07'));
        assert!(!err_text.contains('\n'));
        assert_eq!(
            err_mapped
                .as_ref()
                .and_then(|v| v.get("wit_contract"))
                .and_then(Json::as_str),
            Some("sharbh:core@2.0.0")
        );
        assert_eq!(err_mapped.as_ref().and_then(|v| v.get("extra")), None);

        let long_err_env =
            Json::obj([("payload", Json::obj([("error", Json::s("é".repeat(400)))]))]);
        let long_err = worker_graph_summary_to_lsp(&long_err_env)
            .and_then(|v| v.get("error").and_then(Json::as_str).map(str::to_owned))
            .unwrap_or_default();
        assert!(long_err.len() <= MAX_GRAPH_SUMMARY_ERROR_BYTES);
        assert!(!long_err.is_empty());
    }

    #[test]
    fn execute_command_graph_summary_handles_in_process_and_scrubs_errors() -> Result<(), String> {
        let samples = [
            "csi \x1b[31msecret=sk_live_secret123456\x1b[0m",
            "c1 \u{009B}31mSRX-PQC-SK1:c1canary",
            "nf SRX-PQC-\x1b(BSK1:nfcanary",
            "ctrl \x00\x07\nsk_live_ctrlcanary1234",
        ];
        for sample in samples {
            let cleaned = sanitize_graph_summary_error(sample);
            assert!(cleaned.contains("[REDACTED:K-INV-12]"));
            assert!(!cleaned.contains("canary"));
            assert!(!cleaned.contains("secret123456"));
            assert!(!cleaned.chars().any(is_invisible_or_control));
        }
        let multi = sanitize_graph_summary_error(&"é".repeat(400));
        assert!(multi.len() <= MAX_GRAPH_SUMMARY_ERROR_BYTES);
        assert!(!multi.is_empty());

        let mut srv = LspServer::default();
        let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"workspaceFolders":[{"uri":"file:///tmp/ws","name":"ws"}]}}"#;
        assert!(!srv.handle_message(init).is_empty());
        assert_eq!(
            srv.graph_summary_rel_path("/tmp/ws/src/math.sn"),
            "src/math.sn"
        );
        assert_eq!(
            srv.graph_summary_rel_path("/tmp/graph_summary_test.sn"),
            "graph_summary_test.sn"
        );
        assert_eq!(srv.graph_summary_rel_path("lib/mod.sn"), "lib/mod.sn");
        assert_ne!(
            srv.graph_summary_rel_path("\\tmp\\outside.sn"),
            "tmp/outside.sn"
        );

        let uri = "file:///tmp/graph_summary_test.sn";
        let open = format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","version":1,"text":"pub fn main() -> U32 ! {{}} {{ 1 }}"}}}}}}"#
        );
        assert!(!srv.handle_message(&open).is_empty());

        let cmd = format!(
            r#"{{"jsonrpc":"2.0","id":42,"method":"workspace/executeCommand","params":{{"command":"sn-lsp.graphSummary","arguments":["{uri}"]}}}}"#
        );
        let out = srv.handle_message(&cmd);
        assert_eq!(out.len(), 1);
        let parsed = json::parse_json(&out[0])?;
        let result = parsed
            .get("result")
            .ok_or_else(|| "missing result field".to_owned())?;
        #[cfg(feature = "in-process-oracle")]
        {
            let root = result
                .get("root_blake3")
                .and_then(Json::as_str)
                .ok_or_else(|| "missing root_blake3".to_owned())?;
            assert!(is_nonzero_lower_hex_64(root));
            let node_count = result
                .get("node_count")
                .and_then(Json::as_i64)
                .ok_or_else(|| "missing node_count".to_owned())?;
            assert!(node_count >= 0);
            assert_eq!(
                result.get("wit_contract").and_then(Json::as_str),
                Some("sharbh:core@2.0.0")
            );

            let bad_uri = "file:///tmp/ws/src/bad_summary.sn";
            let bad_open = format!(
                r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{bad_uri}","version":1,"text":"pub fn bad( {{ let x = \"sk_live_inproc_canary99\"; }}"}}}}}}"#
            );
            assert!(!srv.handle_message(&bad_open).is_empty());
            let bad_cmd = format!(
                r#"{{"jsonrpc":"2.0","id":43,"method":"workspace/executeCommand","params":{{"command":"sn-lsp.graphSummary","arguments":["{bad_uri}"]}}}}"#
            );
            let bad_out = srv.handle_message(&bad_cmd);
            assert_eq!(bad_out.len(), 1);
            let bad_parsed = json::parse_json(&bad_out[0])?;
            let err_str = bad_parsed
                .get("result")
                .and_then(|v| v.get("error"))
                .and_then(Json::as_str)
                .ok_or_else(|| "missing error field".to_owned())?;
            assert!(!err_str.is_empty());
            assert!(!err_str.contains("inproc_canary99"));
            assert!(!err_str.chars().any(is_invisible_or_control));
        }
        #[cfg(not(feature = "in-process-oracle"))]
        {
            assert_eq!(result, &Json::Null);
        }
        Ok(())
    }
}
