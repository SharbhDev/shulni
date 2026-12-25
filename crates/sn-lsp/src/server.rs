//! Stateful LSP 3.17 JSON-RPC session dispatcher.

use crate::analysis::{self, DocumentState};
use crate::json::{self, Json};
use crate::text_pos::PositionEncoding;
use crate::transport;
use crate::workspace::WorkspaceScope;
use srx_sn::ir::TargetProfile;
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// Maximum number of simultaneously open documents tracked by [`LspServer`].
pub const MAX_OPEN_DOCUMENTS: usize = 512;

/// Maximum UTF-8 byte size permitted for a single open document buffer.
pub const MAX_DOCUMENT_BYTES: usize = transport::MAX_LSP_MESSAGE_BYTES;

/// In-memory and stdio-capable Shulni LSP server.
#[derive(Debug)]
pub struct LspServer {
    docs: BTreeMap<String, DocumentState>,
    workspace_root: Option<PathBuf>,
    depot_dir: Option<PathBuf>,
    profile: TargetProfile,
    position_encoding: PositionEncoding,
    initialized: bool,
    shutdown_requested: bool,
    exit_code: Option<u8>,
}

impl Default for LspServer {
    fn default() -> Self {
        Self::new(TargetProfile::HostOsSlab)
    }
}

impl LspServer {
    /// Creates a new LSP server configured with `profile`.
    pub fn new(profile: TargetProfile) -> Self {
        Self::with_depot(profile, None)
    }

    /// Creates a new LSP server configured with `profile` and an optional offline `depot_dir`.
    pub fn with_depot(profile: TargetProfile, depot_dir: Option<PathBuf>) -> Self {
        Self {
            docs: BTreeMap::new(),
            workspace_root: None,
            depot_dir,
            profile,
            position_encoding: PositionEncoding::default(),
            initialized: false,
            shutdown_requested: false,
            exit_code: None,
        }
    }

    /// Returns the active offline depot directory, if configured.
    pub fn depot_dir(&self) -> Option<&Path> {
        self.depot_dir.as_deref()
    }

    fn workspace_scope(&self) -> WorkspaceScope<'_> {
        WorkspaceScope {
            open_docs: &self.docs,
            workspace_root: self.workspace_root.as_deref(),
            depot_dir: self.depot_dir.as_deref(),
            position_encoding: self.position_encoding,
        }
    }

    fn analyze(&self, uri: &str, version: i64, text: String) -> DocumentState {
        let mut state = analysis::analyze_document_with_depot(
            uri,
            version,
            text,
            self.profile,
            self.depot_dir.as_deref(),
        );
        state.position_encoding = self.position_encoding;
        state
    }

    /// Returns the active [`TargetProfile`].
    pub const fn profile(&self) -> TargetProfile {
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
        match method {
            "initialize" => {
                if let Some(prof_str) = params
                    .and_then(|p| p.get("initializationOptions"))
                    .and_then(|o| o.get("profile"))
                    .and_then(Json::as_str)
                {
                    self.profile = match prof_str {
                        "rp2350" | "mcu" | "McuStaticVault" | "McuRp2350" => {
                            TargetProfile::McuStaticVault
                        }
                        _ => TargetProfile::HostOsSlab,
                    };
                }
                if let Some(depot_str) = params
                    .and_then(|p| p.get("initializationOptions"))
                    .and_then(|o| o.get("depotDir").or_else(|| o.get("depot")))
                    .and_then(Json::as_str)
                    .filter(|s| !s.is_empty())
                {
                    self.depot_dir = Some(PathBuf::from(depot_str));
                }
                if let Some(root_uri) = params.and_then(|p| p.get("rootUri")).and_then(Json::as_str)
                {
                    self.workspace_root = Some(PathBuf::from(analysis::uri_to_path(root_uri)));
                } else if let Some(root_path) = params
                    .and_then(|p| p.get("rootPath"))
                    .and_then(Json::as_str)
                {
                    self.workspace_root = Some(PathBuf::from(root_path));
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
                            ("textDocumentSync", Json::Number(1)),
                            ("hoverProvider", Json::Bool(true)),
                            ("documentHighlightProvider", Json::Bool(true)),
                            ("foldingRangeProvider", Json::Bool(true)),
                            (
                                "renameProvider",
                                Json::obj([("prepareProvider", Json::Bool(true))]),
                            ),
                            ("documentSymbolProvider", Json::Bool(true)),
                            ("workspaceSymbolProvider", Json::Bool(true)),
                            ("definitionProvider", Json::Bool(true)),
                            ("referencesProvider", Json::Bool(true)),
                            ("documentFormattingProvider", Json::Bool(true)),
                            ("codeActionProvider", Json::Bool(true)),
                            ("inlayHintProvider", Json::Bool(true)),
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
                                    ("full", Json::Bool(true)),
                                ]),
                            ),
                            (
                                "completionProvider",
                                Json::obj([(
                                    "triggerCharacters",
                                    Json::Array(vec![Json::s(":"), Json::s("."), Json::s("{")]),
                                )]),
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
                if text.len() > MAX_DOCUMENT_BYTES
                    || (!self.docs.contains_key(uri) && self.docs.len() >= MAX_OPEN_DOCUMENTS)
                {
                    return Vec::new();
                }
                let version = td.get("version").and_then(Json::as_i64).unwrap_or(1);
                let state = self.analyze(uri, version, text.to_owned());
                let notif =
                    publish_diagnostics(uri, Some(version), analysis::diagnostics_json(&state));
                self.docs.insert(uri.to_owned(), state);
                vec![notif]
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
                if !self.docs.contains_key(uri) && self.docs.len() >= MAX_OPEN_DOCUMENTS {
                    return Vec::new();
                }
                let mut current_text = self
                    .docs
                    .get(uri)
                    .map(|d| d.text.clone())
                    .unwrap_or_default();
                for ch in changes {
                    let Some(new_text) = ch.get("text").and_then(Json::as_str) else {
                        continue;
                    };
                    if new_text.len() > MAX_DOCUMENT_BYTES {
                        return Vec::new();
                    }
                    let range = parse_range(ch.get("range"));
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
                let state = self.analyze(uri, version, current_text);
                let notif =
                    publish_diagnostics(uri, Some(version), analysis::diagnostics_json(&state));
                self.docs.insert(uri.to_owned(), state);
                vec![notif]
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
                if text.len() > MAX_DOCUMENT_BYTES
                    || (!self.docs.contains_key(uri) && self.docs.len() >= MAX_OPEN_DOCUMENTS)
                {
                    return Vec::new();
                }
                let version = self.docs.get(uri).map(|d| d.version).unwrap_or(1);
                let state = self.analyze(uri, version, text);
                let notif =
                    publish_diagnostics(uri, Some(version), analysis::diagnostics_json(&state));
                self.docs.insert(uri.to_owned(), state);
                vec![notif]
            }
            "textDocument/didClose" => {
                let Some(uri) = params
                    .and_then(|p| p.get("textDocument"))
                    .and_then(|td| td.get("uri"))
                    .and_then(Json::as_str)
                else {
                    return Vec::new();
                };
                self.docs.remove(uri);
                vec![publish_diagnostics(uri, None, Json::Array(Vec::new()))]
            }
            "textDocument/documentSymbol" => {
                let uri = extract_uri(params);
                let res = uri
                    .and_then(|u| self.docs.get(u))
                    .map(analysis::document_symbols_json)
                    .unwrap_or_else(|| Json::Array(Vec::new()));
                reply_ok(id, res)
            }
            "textDocument/hover" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => self
                        .docs
                        .get(u)
                        .map(|d| analysis::hover_json(d, line, col))
                        .unwrap_or(Json::Null),
                    _ => Json::Null,
                };
                reply_ok(id, res)
            }
            "textDocument/definition" => {
                let scope = self.workspace_scope();
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => self
                        .docs
                        .get(u)
                        .map(|d| analysis::definition_in_scope_json(d, scope, line, col))
                        .unwrap_or(Json::Null),
                    _ => Json::Null,
                };
                reply_ok(id, res)
            }
            "workspace/symbol" => {
                let query = params
                    .and_then(|p| p.get("query"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let res = analysis::workspace_symbols_in_scope_json(self.workspace_scope(), query);
                reply_ok(id, res)
            }
            "textDocument/references" => {
                let include_decl = params
                    .and_then(|p| p.get("context"))
                    .and_then(|c| c.get("includeDeclaration"))
                    .and_then(Json::as_bool)
                    .unwrap_or(true);
                let scope = self.workspace_scope();
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => self
                        .docs
                        .get(u)
                        .map(|d| {
                            analysis::references_in_scope_json(d, scope, line, col, include_decl)
                        })
                        .unwrap_or_else(|| Json::Array(Vec::new())),
                    _ => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/signatureHelp" => {
                let scope = self.workspace_scope();
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => self
                        .docs
                        .get(u)
                        .map(|d| analysis::signature_help_in_scope_json(d, scope, line, col))
                        .unwrap_or(Json::Null),
                    _ => Json::Null,
                };
                reply_ok(id, res)
            }
            "textDocument/formatting" => {
                let res = extract_uri(params)
                    .and_then(|u| self.docs.get(u))
                    .map(analysis::formatting_json)
                    .unwrap_or_else(|| Json::Array(Vec::new()));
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
                let res = extract_uri(params)
                    .and_then(|u| self.docs.get(u))
                    .map(|d| analysis::code_actions_json(d, sl, el))
                    .unwrap_or_else(|| Json::Array(Vec::new()));
                reply_ok(id, res)
            }
            "textDocument/completion" => {
                let res = extract_uri(params)
                    .and_then(|u| self.docs.get(u))
                    .map(analysis::completion_json)
                    .unwrap_or_else(|| Json::Array(Vec::new()));
                reply_ok(id, res)
            }
            "textDocument/semanticTokens/full" => {
                let res = extract_uri(params)
                    .and_then(|u| self.docs.get(u))
                    .map(analysis::semantic_tokens_full_json)
                    .unwrap_or_else(|| Json::obj([("data", Json::Array(Vec::new()))]));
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
                let res = extract_uri(params)
                    .and_then(|u| self.docs.get(u))
                    .map(|d| analysis::inlay_hints_json(d, sl, el))
                    .unwrap_or_else(|| Json::Array(Vec::new()));
                reply_ok(id, res)
            }
            "textDocument/documentHighlight" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => self
                        .docs
                        .get(u)
                        .map(|d| analysis::document_highlights_json(d, line, col))
                        .unwrap_or_else(|| Json::Array(Vec::new())),
                    _ => Json::Array(Vec::new()),
                };
                reply_ok(id, res)
            }
            "textDocument/foldingRange" => {
                let res = extract_uri(params)
                    .and_then(|u| self.docs.get(u))
                    .map(analysis::folding_ranges_json)
                    .unwrap_or_else(|| Json::Array(Vec::new()));
                reply_ok(id, res)
            }
            "textDocument/prepareRename" => {
                let res = match (extract_uri(params), extract_pos(params)) {
                    (Some(u), Some((line, col))) => self
                        .docs
                        .get(u)
                        .map(|d| analysis::prepare_rename_json(d, line, col))
                        .unwrap_or(Json::Null),
                    _ => Json::Null,
                };
                reply_ok(id, res)
            }
            "textDocument/rename" => {
                let new_name = params.and_then(|p| p.get("newName")).and_then(Json::as_str);
                match (extract_uri(params), extract_pos(params), new_name) {
                    (Some(u), Some((line, col)), Some(name)) => {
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

#[cfg(test)]
mod tests {
    use super::{LspServer, MAX_DOCUMENT_BYTES, MAX_OPEN_DOCUMENTS, fit_message_limit};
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
}
