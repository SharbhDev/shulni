//! Zero-`srx-sn` worker-only document state and empty fallback handlers used when
//! `sn-lsp` is built with `--no-default-features` (`not(feature = "in-process-oracle")`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub use crate::doc_text::{
    MAX_CODE_ACTION_KINDS, MAX_SELECTION_RANGE_POSITIONS, SEMANTIC_TOKEN_MODIFIERS,
    SEMANTIC_TOKEN_TYPES, apply_text_change, document_end_position, uri_to_path,
};
use crate::json::Json;
use crate::profile::LspProfile;
use crate::sha256;
use crate::text_pos::PositionEncoding;
use crate::workspace::WorkspaceScope;

/// Lightweight open-document state when `sn-lsp` delegates analysis to `srx-sn worker --stdio`.
#[derive(Debug, Clone)]
pub struct DocumentState {
    pub uri: String,
    pub path: String,
    pub version: i64,
    pub text: String,
    pub content_hash: String,
    /// Unit of every LSP `character` that this document sends and receives.
    pub position_encoding: PositionEncoding,
}

/// Constructs a worker-mode `DocumentState` without invoking in-process `srx-sn`.
pub fn analyze_document_with_overlays(
    uri: &str,
    version: i64,
    text: String,
    _profile: impl Into<LspProfile>,
    _depot_dir: Option<&Path>,
    _open_overlays: &BTreeMap<PathBuf, String>,
) -> DocumentState {
    let path = uri_to_path(uri);
    let content_hash = sha256::sha256_hex(text.as_bytes());
    DocumentState {
        uri: uri.to_owned(),
        path,
        version,
        text,
        content_hash,
        position_encoding: PositionEncoding::default(),
    }
}

pub fn diagnostics_json(_doc: &DocumentState) -> Json {
    Json::Array(Vec::new())
}

pub fn document_symbols_json(_doc: &DocumentState) -> Json {
    Json::Array(Vec::new())
}

pub fn hover_json(_doc: &DocumentState, _line0: usize, _col0: usize) -> Json {
    Json::Null
}

pub fn definition_in_scope_json(
    _doc: &DocumentState,
    _scope: WorkspaceScope<'_>,
    _line0: usize,
    _col0: usize,
) -> Json {
    Json::Null
}

pub fn declaration_in_scope_json(
    _doc: &DocumentState,
    _scope: WorkspaceScope<'_>,
    _line0: usize,
    _col0: usize,
) -> Json {
    Json::Null
}

pub fn formatting_json(_doc: &DocumentState) -> Json {
    Json::Array(Vec::new())
}

pub fn organize_imports_edit_json(_doc: &DocumentState) -> Option<Json> {
    None
}

pub fn will_save_wait_until_json(_doc: &DocumentState) -> Json {
    Json::Array(Vec::new())
}

pub fn code_actions_with_only_json(
    _doc: &DocumentState,
    _req_start_line: u32,
    _req_end_line: u32,
    _only: &[&str],
) -> Json {
    Json::Array(Vec::new())
}

pub fn resolve_code_action_in_scope_json(action: &Json, _scope: WorkspaceScope<'_>) -> Json {
    action.clone()
}

pub fn on_type_formatting_json(
    _doc: &DocumentState,
    _line0: usize,
    _col0: usize,
    _ch: &str,
) -> Json {
    Json::Array(Vec::new())
}

pub fn completion_json(_doc: &DocumentState) -> Json {
    Json::Array(Vec::new())
}

pub fn completion_in_scope_json(
    _doc: &DocumentState,
    _scope: WorkspaceScope<'_>,
    _line0: usize,
    _col0: usize,
) -> Json {
    Json::Array(Vec::new())
}

pub fn resolve_completion_item_in_scope_json(item: &Json, _scope: WorkspaceScope<'_>) -> Json {
    item.clone()
}

pub fn semantic_tokens_raw(_doc: &DocumentState) -> Vec<u32> {
    Vec::new()
}

pub fn semantic_tokens_full_with_id_json(result_id: &str, _data: &[u32]) -> Json {
    Json::obj([
        ("resultId", Json::s(result_id)),
        ("data", Json::Array(Vec::new())),
    ])
}

pub fn semantic_tokens_delta_json(result_id: &str, _prev: &[u32], _next: &[u32]) -> Json {
    Json::obj([
        ("resultId", Json::s(result_id)),
        ("edits", Json::Array(Vec::new())),
    ])
}

pub fn semantic_tokens_range_json(
    _doc: &DocumentState,
    _start_line0: usize,
    _start_col0: usize,
    _end_line0: usize,
    _end_col0: usize,
) -> Json {
    Json::obj([("data", Json::Array(Vec::new()))])
}

pub fn inlay_hints_json(_doc: &DocumentState, _start_line0: usize, _end_line0: usize) -> Json {
    Json::Array(Vec::new())
}

pub fn resolve_inlay_hint_in_scope_json(hint: &Json, _scope: WorkspaceScope<'_>) -> Json {
    hint.clone()
}

pub fn workspace_symbols_in_scope_json(_scope: WorkspaceScope<'_>, _query: &str) -> Json {
    Json::Array(Vec::new())
}

pub fn resolve_workspace_symbol_in_scope_json(sym: &Json, _scope: WorkspaceScope<'_>) -> Json {
    sym.clone()
}

pub fn references_in_scope_json(
    _doc: &DocumentState,
    _scope: WorkspaceScope<'_>,
    _line0: usize,
    _col0: usize,
    _include_declaration: bool,
) -> Json {
    Json::Array(Vec::new())
}

pub fn signature_help_in_scope_json(
    _doc: &DocumentState,
    _scope: WorkspaceScope<'_>,
    _line0: usize,
    _col0: usize,
) -> Json {
    Json::Null
}

pub fn document_highlights_json(_doc: &DocumentState, _line0: usize, _col0: usize) -> Json {
    Json::Array(Vec::new())
}

pub fn folding_ranges_json(_doc: &DocumentState) -> Json {
    Json::Array(Vec::new())
}

pub fn prepare_rename_json(_doc: &DocumentState, _line0: usize, _col0: usize) -> Json {
    Json::Null
}

pub fn rename_in_scope_json(
    _doc: &DocumentState,
    _scope: WorkspaceScope<'_>,
    _line0: usize,
    _col0: usize,
    _new_name: &str,
) -> Result<Json, String> {
    Err("rename requires in-process-oracle or worker support".to_owned())
}

pub fn type_definition_in_scope_json(
    _doc: &DocumentState,
    _scope: WorkspaceScope<'_>,
    _line0: usize,
    _col0: usize,
) -> Json {
    Json::Null
}

pub fn prepare_call_hierarchy_in_scope_json(
    _doc: &DocumentState,
    _scope: WorkspaceScope<'_>,
    _line0: usize,
    _col0: usize,
) -> Json {
    Json::Array(Vec::new())
}

pub fn outgoing_calls_in_scope_json(_item: &Json, _scope: WorkspaceScope<'_>) -> Json {
    Json::Array(Vec::new())
}

pub fn incoming_calls_in_scope_json(_item: &Json, _scope: WorkspaceScope<'_>) -> Json {
    Json::Array(Vec::new())
}

pub fn implementation_in_scope_json(
    _doc: &DocumentState,
    _scope: WorkspaceScope<'_>,
    _line0: usize,
    _col0: usize,
) -> Json {
    Json::Array(Vec::new())
}

pub fn selection_ranges_json(_doc: &DocumentState, _positions: &[(usize, usize)]) -> Json {
    Json::Array(Vec::new())
}

pub fn document_links_in_scope_json(_doc: &DocumentState, _scope: WorkspaceScope<'_>) -> Json {
    Json::Array(Vec::new())
}

pub fn resolve_document_link_in_scope_json(link: &Json, _scope: WorkspaceScope<'_>) -> Json {
    link.clone()
}

pub fn code_lens_in_scope_json(_doc: &DocumentState, _scope: WorkspaceScope<'_>) -> Json {
    Json::Array(Vec::new())
}

pub fn resolve_code_lens_in_scope_json(lens: &Json, _scope: WorkspaceScope<'_>) -> Json {
    lens.clone()
}

pub fn linked_editing_ranges_json(_doc: &DocumentState, _line0: usize, _col0: usize) -> Json {
    Json::Null
}

pub fn prepare_type_hierarchy_in_scope_json(
    _doc: &DocumentState,
    _scope: WorkspaceScope<'_>,
    _line0: usize,
    _col0: usize,
) -> Json {
    Json::Array(Vec::new())
}

pub fn type_hierarchy_supertypes_in_scope_json(_item: &Json, _scope: WorkspaceScope<'_>) -> Json {
    Json::Array(Vec::new())
}

pub fn type_hierarchy_subtypes_in_scope_json(_item: &Json, _scope: WorkspaceScope<'_>) -> Json {
    Json::Array(Vec::new())
}

pub fn will_rename_files_in_scope_json(
    _renames: &[(String, String)],
    _scope: WorkspaceScope<'_>,
) -> Json {
    Json::Null
}

pub fn monikers_in_scope_json(
    _doc: &DocumentState,
    _scope: WorkspaceScope<'_>,
    _line0: usize,
    _col0: usize,
) -> Json {
    Json::Array(Vec::new())
}
