//! Regression tests: large documents and large results keep `sn-lsp` running and linear.
//!
//! The documents below are sized so a per-item rescan of the line or the document does not
//! finish in a test run. The tests do not measure time.

use sn_lsp::LspServer;
use sn_lsp::analysis::{self, MAX_OCCURRENCE_RESULTS, MAX_PUBLISHED_DIAGNOSTICS};
use sn_lsp::json::{self, Json};
use sn_lsp::transport;
use srx_sn::ir::TargetProfile;
use std::collections::BTreeMap;
use std::io::{BufReader, Cursor};

fn frame_all(msgs: &[Json]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for msg in msgs {
        transport::write_message(&mut out, &json::to_json_string(msg))?;
    }
    Ok(out)
}

fn read_all_frames(bytes: &[u8]) -> Result<Vec<Json>, String> {
    let mut reader = BufReader::new(Cursor::new(bytes));
    let mut out = Vec::new();
    while let Some(raw) = transport::read_message(&mut reader)? {
        out.push(json::parse_json(&raw)?);
    }
    Ok(out)
}

fn request(id: i64, method: &str, params: Json) -> Json {
    Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(id)),
        ("method", Json::s(method)),
        ("params", params),
    ])
}

fn notification(method: &str, params: Json) -> Json {
    Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("method", Json::s(method)),
        ("params", params),
    ])
}

fn did_open(uri: &str, text: &str) -> Json {
    notification(
        "textDocument/didOpen",
        Json::obj([(
            "textDocument",
            Json::obj([
                ("uri", Json::s(uri)),
                ("version", Json::Number(1)),
                ("text", Json::s(text)),
            ]),
        )]),
    )
}

fn open(text: &str) -> analysis::DocumentState {
    analysis::analyze_document(
        "file:///tmp/sn-lsp-bounds.sn",
        1,
        text.to_owned(),
        TargetProfile::HostOsSlab,
    )
}

#[test]
fn did_open_with_too_many_diagnostics_keeps_stdio_server_running() -> Result<(), String> {
    // Given: 60_000 lines of `$`, one lexer error per line (over 8 MiB as full diagnostics).
    let uri = "file:///tmp/sn-lsp-bounds-dollars.sn";
    let text = "$\n".repeat(60_000);
    let input = frame_all(&[
        request(1, "initialize", Json::obj([])),
        did_open(uri, &text),
        did_open(uri, &text),
        request(
            2,
            "textDocument/documentSymbol",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
        ),
        request(3, "shutdown", Json::Null),
        notification("exit", Json::Null),
    ])?;
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let mut output = Vec::new();

    // When: the stdio loop handles the open, the reopen, and later requests.
    let code = server.run_stdio(&mut BufReader::new(Cursor::new(input)), &mut output)?;

    // Then: the server answers every request and exits only on `exit`.
    assert_eq!(code, 0);
    let frames = read_all_frames(&output)?;
    let ids: Vec<i64> = frames
        .iter()
        .filter_map(|f| f.get("id").and_then(Json::as_i64))
        .collect();
    assert_eq!(ids, vec![1, 2, 3]);
    let published: Vec<&[Json]> = frames
        .iter()
        .filter(|f| {
            f.get("method").and_then(Json::as_str) == Some("textDocument/publishDiagnostics")
        })
        .filter_map(|f| f.get("params")?.get("diagnostics")?.as_array())
        .collect();
    assert_eq!(published.len(), 2);
    for diags in published {
        assert_eq!(diags.len(), MAX_PUBLISHED_DIAGNOSTICS + 1);
        let last_line = diags[MAX_PUBLISHED_DIAGNOSTICS - 1]
            .get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Json::as_i64);
        assert_eq!(last_line, Some(999));
        let marker = &diags[MAX_PUBLISHED_DIAGNOSTICS];
        assert_eq!(
            marker.get("code").and_then(Json::as_str),
            Some("LSP_DIAGNOSTICS_TRUNCATED")
        );
        assert!(
            marker
                .get("message")
                .and_then(Json::as_str)
                .is_some_and(|m| m.starts_with("59000 more diagnostics"))
        );
    }
    Ok(())
}

#[test]
fn semantic_tokens_on_long_line_of_plain_identifiers_report_utf16_column() {
    // Given: one line with 200_000 lowercase non-keyword identifiers, then `😀 let`.
    let pairs = 200_000usize;
    let doc = open(&format!("{}😀 let", "a ".repeat(pairs)));

    // When: the editor requests full semantic tokens.
    let res = analysis::semantic_tokens_full_json(&doc);

    // Then: only `let` is a token, at the UTF-16 column after the emoji (2 units).
    let data: Vec<i64> = res
        .get("data")
        .and_then(Json::as_array)
        .map(|d| d.iter().filter_map(Json::as_i64).collect())
        .unwrap_or_default();
    let expected_col = i64::try_from(pairs * 2 + 3).unwrap_or(i64::MAX);
    assert_eq!(data, vec![0, expected_col, 3, 0, 0]);
}

#[test]
fn document_highlight_on_long_line_stops_at_result_cap() {
    // Given: one line with 200_000 occurrences of `a`, the first one assigned.
    let doc = open(&format!("let a = 1 {}", "a ".repeat(200_000)));

    // When: the caret rests on the first `a`.
    let res = analysis::document_highlights_json(&doc, 0, 4);

    // Then: the result holds the cap, the write first and reads after it.
    let items = res.as_array().unwrap_or(&[]);
    assert_eq!(items.len(), MAX_OCCURRENCE_RESULTS);
    let kinds: Vec<i64> = items
        .iter()
        .take(3)
        .filter_map(|h| h.get("kind").and_then(Json::as_i64))
        .collect();
    assert_eq!(kinds, vec![3, 2, 2]);
}

#[test]
fn references_stop_at_result_cap() {
    // Given: one document with more occurrences of `a` than the cap.
    let doc = open(&"a\n".repeat(MAX_OCCURRENCE_RESULTS + 5));

    // When: the editor requests references for `a`.
    let res = analysis::references_json(&doc, &BTreeMap::new(), None, 0, 0, true);

    // Then: the list holds exactly the cap, in document order.
    let items = res.as_array().unwrap_or(&[]);
    assert_eq!(items.len(), MAX_OCCURRENCE_RESULTS);
}

#[test]
fn rename_with_more_edits_than_cap_is_refused() {
    // Given: one document with more occurrences of `a` than the cap.
    let doc = open(&"a\n".repeat(MAX_OCCURRENCE_RESULTS + 1));

    // When: the editor renames `a`.
    let res = analysis::rename_json(&doc, &BTreeMap::new(), None, 0, 0, "b");

    // Then: the rename fails as a whole; it never applies a partial edit.
    assert!(res.is_err_and(|msg| msg.contains("rename refused")));
}

#[test]
fn call_hierarchy_enforces_result_cap_and_depth_guard() -> Result<(), String> {
    use sn_lsp::analysis::MAX_CALL_HIERARCHY_RESULTS;
    use sn_lsp::text_pos::PositionEncoding;
    use sn_lsp::workspace::WorkspaceScope;

    let mut src = String::from("pub fn leaf(x: U32) -> U32 ! {} { x }\n");
    let count = MAX_CALL_HIERARCHY_RESULTS + 40;
    for i in 0..count {
        src.push_str(&format!("pub fn c{i}() -> U32 ! {{}} {{ leaf(1) }}\n"));
    }
    let mut open_docs = BTreeMap::new();
    let uri = "file:///tmp/sn-lsp-ch-bounds.sn".to_owned();
    let doc = analysis::analyze_document(&uri, 1, src, TargetProfile::HostOsSlab);
    open_docs.insert(uri.clone(), doc.clone());
    let scope = WorkspaceScope {
        open_docs: &open_docs,
        workspace_root: None,
        workspace_folders: &[],
        depot_dir: None,
        position_encoding: PositionEncoding::default(),
    };
    let prep = analysis::prepare_call_hierarchy_in_scope_json(&doc, scope, 0, 7);
    let item = prep
        .as_array()
        .and_then(|a| a.first())
        .ok_or("missing prepared callHierarchy item")?;
    let incoming = analysis::incoming_calls_in_scope_json(item, scope);
    assert_eq!(
        incoming.as_array().map(|a| a.len()),
        Some(MAX_CALL_HIERARCHY_RESULTS)
    );

    // Deeply nested expression block must terminate safely without overflowing the stack.
    let nested = format!(
        "pub fn deep(x: U32) -> U32 ! {{}} {{\n{}x{}\n}}\n",
        "if x > 0 { ".repeat(80),
        " } else { 0 }".repeat(80)
    );
    let deep_uri = "file:///tmp/sn-lsp-ch-deep.sn".to_owned();
    let deep_doc = analysis::analyze_document(&deep_uri, 1, nested, TargetProfile::HostOsSlab);
    let mut deep_docs = BTreeMap::new();
    deep_docs.insert(deep_uri.clone(), deep_doc.clone());
    let deep_scope = WorkspaceScope {
        open_docs: &deep_docs,
        workspace_root: None,
        workspace_folders: &[],
        depot_dir: None,
        position_encoding: PositionEncoding::default(),
    };
    let deep_prep = analysis::prepare_call_hierarchy_in_scope_json(&deep_doc, deep_scope, 0, 7);
    if let Some(deep_item) = deep_prep.as_array().and_then(|a| a.first()) {
        let out = analysis::outgoing_calls_in_scope_json(deep_item, deep_scope);
        assert!(out.as_array().is_some());
    }
    Ok(())
}

#[test]
fn implementation_and_selection_range_enforce_caps() {
    use sn_lsp::analysis::{MAX_IMPLEMENTATION_RESULTS, MAX_SELECTION_RANGE_POSITIONS};
    use sn_lsp::text_pos::PositionEncoding;
    use sn_lsp::workspace::WorkspaceScope;

    let mut src = String::from("pub interface Tick { fn step(x: U32) -> U32 ! {} }\n");
    for i in 0..(MAX_IMPLEMENTATION_RESULTS + 30) {
        src.push_str(&format!(
            "pub struct T{i} {{ v: U32 }}\nimpl Tick for T{i} {{ pub fn step(x: U32) -> U32 ! {{}} {{ x }} }}\n"
        ));
    }
    let uri = "file:///tmp/sn-lsp-impl-bounds.sn".to_owned();
    let doc = analysis::analyze_document(&uri, 1, src, TargetProfile::HostOsSlab);
    let mut open_docs = BTreeMap::new();
    open_docs.insert(uri.clone(), doc.clone());
    let scope = WorkspaceScope {
        open_docs: &open_docs,
        workspace_root: None,
        workspace_folders: &[],
        depot_dir: None,
        position_encoding: PositionEncoding::default(),
    };
    let impls = analysis::implementation_in_scope_json(&doc, scope, 0, 15);
    assert_eq!(
        impls.as_array().map(|a| a.len()),
        Some(MAX_IMPLEMENTATION_RESULTS)
    );

    let positions: Vec<(usize, usize)> = (0..(MAX_SELECTION_RANGE_POSITIONS + 20))
        .map(|_| (0, 15))
        .collect();
    let sr = analysis::selection_ranges_json(&doc, &positions);
    assert_eq!(
        sr.as_array().map(|a| a.len()),
        Some(MAX_SELECTION_RANGE_POSITIONS)
    );
}

#[test]
fn document_link_and_code_lens_enforce_caps() {
    use sn_lsp::analysis::{MAX_CODE_LENSES, MAX_DOCUMENT_LINKS};
    use sn_lsp::text_pos::PositionEncoding;
    use sn_lsp::workspace::WorkspaceScope;

    let helper_uri = "file:///tmp/helper.sn".to_owned();
    let helper_doc = analysis::analyze_document(
        &helper_uri,
        1,
        "pub fn item() -> U32 ! {} { 1 }\n".to_owned(),
        TargetProfile::HostOsSlab,
    );
    let mut main_src = String::new();
    for i in 0..(MAX_DOCUMENT_LINKS + 30) {
        main_src.push_str(&format!("use helper::item as u{i}\n"));
    }
    for i in 0..(MAX_CODE_LENSES + 30) {
        main_src.push_str(&format!("pub fn f{i}() -> U32 ! {{}} {{ {i} }}\n"));
    }
    let main_uri = "file:///tmp/sn-lsp-dl-main.sn".to_owned();
    let main_doc = analysis::analyze_document(&main_uri, 1, main_src, TargetProfile::HostOsSlab);
    let mut open_docs = BTreeMap::new();
    open_docs.insert(helper_uri, helper_doc);
    open_docs.insert(main_uri, main_doc.clone());
    let scope = WorkspaceScope {
        open_docs: &open_docs,
        workspace_root: None,
        workspace_folders: &[],
        depot_dir: None,
        position_encoding: PositionEncoding::default(),
    };
    let links = analysis::document_links_in_scope_json(&main_doc, scope);
    assert_eq!(links.as_array().map(|a| a.len()), Some(MAX_DOCUMENT_LINKS));
    let lenses = analysis::code_lens_in_scope_json(&main_doc, scope);
    assert_eq!(lenses.as_array().map(|a| a.len()), Some(MAX_CODE_LENSES));
}

#[test]
fn linked_editing_and_watched_files_enforce_caps() {
    use sn_lsp::analysis::MAX_LINKED_EDITING_RANGES;
    use sn_lsp::server::MAX_WATCHED_FILE_CHANGES;

    let mut body = String::from("pub fn big(v: U32) -> U32 ! {} {\n    let s: U32 = 0\n");
    for _ in 0..MAX_LINKED_EDITING_RANGES {
        body.push_str("    s += v\n");
    }
    body.push_str("    s\n}\n");
    let doc = analysis::analyze_document(
        "file:///tmp/sn-lsp-le-cap.sn",
        1,
        body,
        TargetProfile::HostOsSlab,
    );
    assert_eq!(
        analysis::linked_editing_ranges_json(&doc, 0, 11),
        Json::Null
    );

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let changes: Vec<Json> = (0..(MAX_WATCHED_FILE_CHANGES + 40))
        .map(|i| {
            Json::obj([
                ("uri", Json::s(format!("file:///tmp/none_{i}.md"))),
                ("type", Json::Number(2)),
            ])
        })
        .collect();
    let out = server.handle_message(&json::to_json_string(&notification(
        "workspace/didChangeWatchedFiles",
        Json::obj([("changes", Json::Array(changes))]),
    )));
    assert!(out.is_empty());
}

#[test]
fn sn_lsp_binary_handles_max_tree_depth_without_stack_overflow() -> Result<(), String> {
    use srx_sn::frontend::MAX_TREE_DEPTH;
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let ok_ops = MAX_TREE_DEPTH - 2;
    let over_ops = MAX_TREE_DEPTH + 2;
    let ok_src = format!(
        "pub fn deep_ok(v: U64) -> U64 ! {{}} {{\n    v{}\n}}\n",
        " + v".repeat(ok_ops)
    );
    let over_src = format!(
        "pub fn deep_over(v: U64) -> U64 ! {{}} {{\n    v{}\n}}\n",
        " + v".repeat(over_ops)
    );
    let ok_uri = "file:///tmp/sn-lsp-deep-ok.sn";
    let over_uri = "file:///tmp/sn-lsp-deep-over.sn";
    let input = frame_all(&[
        request(1, "initialize", Json::obj([])),
        did_open(ok_uri, &ok_src),
        request(
            2,
            "textDocument/documentSymbol",
            Json::obj([("textDocument", Json::obj([("uri", Json::s(ok_uri))]))]),
        ),
        did_open(over_uri, &over_src),
        request(3, "shutdown", Json::Null),
        notification("exit", Json::Null),
    ])?;

    let mut child = Command::new(env!("CARGO_BIN_EXE_sn-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn sn-lsp: {e}"))?;
    {
        let mut stdin = child.stdin.take().ok_or("missing stdin")?;
        stdin
            .write_all(&input)
            .map_err(|e| format!("write stdin: {e}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait sn-lsp: {e}"))?;
    assert_eq!(
        output.status.code(),
        Some(0),
        "sn-lsp failed ({:?}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let frames = read_all_frames(&output.stdout)?;
    let ok_diags = frames
        .iter()
        .find(|f| {
            f.get("method").and_then(Json::as_str) == Some("textDocument/publishDiagnostics")
                && f.get("params")
                    .and_then(|p| p.get("uri"))
                    .and_then(Json::as_str)
                    == Some(ok_uri)
        })
        .and_then(|f| f.get("params")?.get("diagnostics")?.as_array())
        .ok_or("missing ok_uri diagnostics")?;
    assert!(
        ok_diags.is_empty(),
        "expected 0 diagnostics, got {ok_diags:?}"
    );

    let syms = frames
        .iter()
        .find(|f| f.get("id").and_then(Json::as_i64) == Some(2))
        .and_then(|f| f.get("result")?.as_array())
        .ok_or("missing documentSymbol response")?;
    assert!(
        syms.iter()
            .any(|s| s.get("name").and_then(Json::as_str) == Some("deep_ok")),
        "missing deep_ok symbol: {syms:?}"
    );

    let over_diags = frames
        .iter()
        .find(|f| {
            f.get("method").and_then(Json::as_str) == Some("textDocument/publishDiagnostics")
                && f.get("params")
                    .and_then(|p| p.get("uri"))
                    .and_then(Json::as_str)
                    == Some(over_uri)
        })
        .and_then(|f| f.get("params")?.get("diagnostics")?.as_array())
        .ok_or("missing over_uri diagnostics")?;
    assert!(
        over_diags
            .iter()
            .any(|d| d.get("code").and_then(Json::as_str) == Some("SYN_NEST_DEPTH")),
        "expected SYN_NEST_DEPTH diagnostic, got {over_diags:?}"
    );
    Ok(())
}

#[test]
fn type_hierarchy_and_workspace_diagnostic_enforce_caps() -> Result<(), String> {
    use sn_lsp::analysis::MAX_TYPE_HIERARCHY_RESULTS;
    use sn_lsp::server::MAX_WORKSPACE_DIAGNOSTIC_PREVIOUS_IDS;

    let mut src = String::from("pub interface Tag {\n    fn id(x: U32) -> U32 ! {}\n}\n");
    for i in 0..(MAX_TYPE_HIERARCHY_RESULTS + 20) {
        src.push_str(&format!(
            "pub struct T{i} {{ v: U32 }}\nimpl Tag for T{i} {{ pub fn id(x: U32) -> U32 ! {{}} {{ x }} }}\n"
        ));
    }
    let uri = "file:///tmp/sn-lsp-th-cap.sn";
    let doc = analysis::analyze_document(uri, 1, src, TargetProfile::HostOsSlab);
    let mut open_docs = BTreeMap::new();
    open_docs.insert(uri.to_owned(), doc.clone());
    let scope = sn_lsp::workspace::WorkspaceScope {
        open_docs: &open_docs,
        workspace_root: None,
        workspace_folders: &[],
        depot_dir: None,
        position_encoding: doc.position_encoding,
    };
    let prep = analysis::prepare_type_hierarchy_in_scope_json(&doc, scope, 0, 15);
    let item = prep
        .as_array()
        .and_then(|a| a.first())
        .ok_or("missing Tag TypeHierarchyItem")?;
    let subs = analysis::type_hierarchy_subtypes_in_scope_json(item, scope);
    assert_eq!(
        subs.as_array().map(<[_]>::len),
        Some(MAX_TYPE_HIERARCHY_RESULTS)
    );

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let prev_ids: Vec<Json> = (0..(MAX_WORKSPACE_DIAGNOSTIC_PREVIOUS_IDS + 90))
        .map(|i| {
            Json::obj([
                ("uri", Json::s(format!("file:///tmp/prev_{i}.sn"))),
                ("value", Json::s("deadbeef")),
            ])
        })
        .collect();
    let resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&request(
            1,
            "workspace/diagnostic",
            Json::obj([("previousResultIds", Json::Array(prev_ids))]),
        )))[0],
    )?;
    assert_eq!(
        resp.get("result")
            .and_then(|r| r.get("items"))
            .and_then(Json::as_array)
            .map(<[_]>::len),
        Some(0)
    );
    Ok(())
}

#[test]
fn completion_and_workspace_folders_enforce_caps() -> Result<(), String> {
    use sn_lsp::analysis::MAX_COMPLETION_ITEMS;
    use sn_lsp::server::MAX_WORKSPACE_FOLDERS;

    let mut src = String::from("pub struct Big {\n");
    for i in 0..(MAX_COMPLETION_ITEMS + 20) {
        src.push_str(&format!("    f{i}: U32,\n"));
    }
    src.push_str("}\npub fn use_big(b: &Big) -> U32 ! {} {\n    b.\n}\n");
    let uri = "file:///tmp/sn-lsp-comp-cap.sn";
    let doc = analysis::analyze_document(uri, 1, src, TargetProfile::HostOsSlab);
    let mut open_docs = BTreeMap::new();
    open_docs.insert(uri.to_owned(), doc.clone());
    let scope = sn_lsp::workspace::WorkspaceScope {
        open_docs: &open_docs,
        workspace_root: None,
        workspace_folders: &[],
        depot_dir: None,
        position_encoding: doc.position_encoding,
    };
    let line_no = MAX_COMPLETION_ITEMS + 20 + 3;
    let items = analysis::completion_in_scope_json(&doc, scope, line_no, 6);
    assert_eq!(items.as_array().map(<[_]>::len), Some(MAX_COMPLETION_ITEMS));

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let added: Vec<Json> = (0..(MAX_WORKSPACE_FOLDERS + 40))
        .map(|i| {
            Json::obj([
                ("uri", Json::s(format!("file:///tmp/wf_{i}"))),
                ("name", Json::s(format!("wf_{i}"))),
            ])
        })
        .collect();
    let _ = server.handle_message(&json::to_json_string(&notification(
        "workspace/didChangeWorkspaceFolders",
        Json::obj([(
            "event",
            Json::obj([
                ("added", Json::Array(added)),
                ("removed", Json::Array(Vec::new())),
            ]),
        )]),
    )));
    assert_eq!(server.workspace_folders().len(), MAX_WORKSPACE_FOLDERS);
    Ok(())
}

#[test]
fn semantic_tokens_delta_and_completion_resolve_enforce_caps() {
    use sn_lsp::analysis::MAX_COMPLETION_RESOLVE_LABEL_BYTES;

    let open_docs = BTreeMap::new();
    let scope = sn_lsp::workspace::WorkspaceScope {
        open_docs: &open_docs,
        workspace_root: None,
        workspace_folders: &[],
        depot_dir: None,
        position_encoding: sn_lsp::text_pos::PositionEncoding::Utf16,
    };
    let huge_label = "x".repeat(MAX_COMPLETION_RESOLVE_LABEL_BYTES + 16);
    let item = Json::obj([("label", Json::s(huge_label))]);
    let resolved = analysis::resolve_completion_item_in_scope_json(&item, scope);
    assert!(resolved.get("documentation").is_none());

    let mut prev: Vec<u32> = (0..(16_384 * 5)).map(|i| i as u32).collect();
    let mut next = prev.clone();
    next[50_000] = 999_999;
    let delta = analysis::semantic_tokens_delta_json("r2", &prev, &next);
    let edits = delta.get("edits").and_then(Json::as_array).unwrap_or(&[]);
    assert_eq!(edits.len(), 1);
    let st = edits[0].get("start").and_then(Json::as_i64).unwrap_or(0) as usize;
    let del = edits[0]
        .get("deleteCount")
        .and_then(Json::as_i64)
        .unwrap_or(0) as usize;
    let ins: Vec<u32> = edits[0]
        .get("data")
        .and_then(Json::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Json::as_i64)
                .map(|v| v as u32)
                .collect()
        })
        .unwrap_or_default();
    prev.splice(st..st + del, ins);
    assert_eq!(prev, next);
}

#[test]
fn on_type_formatting_and_code_action_only_enforce_caps() -> Result<(), String> {
    use sn_lsp::analysis::{MAX_CODE_ACTION_KINDS, MAX_ON_TYPE_INDENT_LEVEL};

    let mut deep = String::new();
    for _ in 0..(MAX_ON_TYPE_INDENT_LEVEL + 20) {
        deep.push_str("{\n");
    }
    deep.push_str("x\n");
    let doc = analysis::analyze_document(
        "file:///tmp/sn-lsp-ot-cap.sn",
        1,
        deep,
        TargetProfile::HostOsSlab,
    );
    let edits = analysis::on_type_formatting_json(&doc, MAX_ON_TYPE_INDENT_LEVEL + 20, 0, "\n");
    let new_text = edits
        .as_array()
        .and_then(|a| a.first())
        .and_then(|e| e.get("newText"))
        .and_then(Json::as_str)
        .ok_or("missing capped indent edit")?;
    assert_eq!(new_text.len(), MAX_ON_TYPE_INDENT_LEVEL * 4);

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let only: Vec<Json> = (0..(MAX_CODE_ACTION_KINDS + 20))
        .map(|i| Json::s(format!("custom.kind_{i}")))
        .collect();
    let resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&request(
            1,
            "textDocument/codeAction",
            Json::obj([
                (
                    "textDocument",
                    Json::obj([("uri", Json::s("file:///tmp/none.sn"))]),
                ),
                ("context", Json::obj([("only", Json::Array(only))])),
            ]),
        )))[0],
    )?;
    assert_eq!(
        resp.get("result").and_then(Json::as_array).map(<[_]>::len),
        Some(0)
    );
    Ok(())
}

#[test]
fn resolve_providers_and_file_operations_enforce_caps_and_uri_hygiene() -> Result<(), String> {
    use sn_lsp::analysis::MAX_RESOLVE_IDENTIFIER_BYTES;
    use sn_lsp::server::MAX_FILE_OPERATIONS;

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let oversized = "a".repeat(MAX_RESOLVE_IDENTIFIER_BYTES + 16);
    for method in [
        "inlayHint/resolve",
        "codeLens/resolve",
        "documentLink/resolve",
    ] {
        let non_obj = json::parse_json(
            &server.handle_message(&json::to_json_string(&request(1, method, Json::Null)))[0],
        )?;
        assert_eq!(non_obj.get("result"), Some(&Json::Null));

        let payload = Json::obj([(
            "data",
            Json::obj([
                ("uri", Json::s("file:///tmp/missing.sn")),
                ("name", Json::s(&oversized)),
                ("module", Json::s(&oversized)),
                ("kind", Json::s("callers")),
            ]),
        )]);
        let resp = json::parse_json(
            &server.handle_message(&json::to_json_string(&request(2, method, payload)))[0],
        )?;
        let res = resp.get("result").ok_or("missing resolve result")?;
        assert!(res.get("tooltip").is_none());
        assert!(res.get("command").is_none());
        assert!(res.get("target").is_none());
    }

    let create_files: Vec<Json> = (0..(MAX_FILE_OPERATIONS + 20))
        .map(|i| Json::obj([("uri", Json::s(format!("file:///tmp/f_{i}.sn")))]))
        .collect();
    assert!(
        server
            .handle_message(&json::to_json_string(&notification(
                "workspace/didCreateFiles",
                Json::obj([("files", Json::Array(create_files))]),
            )))
            .is_empty()
    );

    let rename_files: Vec<Json> = (0..(MAX_FILE_OPERATIONS + 20))
        .map(|i| {
            Json::obj([
                ("oldUri", Json::s(format!("file:///tmp/old_{i}.sn"))),
                ("newUri", Json::s(format!("file:///tmp/new_{i}.sn"))),
            ])
        })
        .collect();
    assert!(
        server
            .handle_message(&json::to_json_string(&notification(
                "workspace/didRenameFiles",
                Json::obj([("files", Json::Array(rename_files))]),
            )))
            .is_empty()
    );

    let bidi_delete = notification(
        "workspace/didDeleteFiles",
        Json::obj([(
            "files",
            Json::Array(vec![Json::obj([(
                "uri",
                Json::s("file:///tmp/\u{202E}evil.sn"),
            )])]),
        )]),
    );
    assert!(
        server
            .handle_message(&json::to_json_string(&bidi_delete))
            .is_empty()
    );
    Ok(())
}

#[test]
fn will_rename_moniker_and_resolve_enforce_caps_and_uri_hygiene() -> Result<(), String> {
    use sn_lsp::analysis::MAX_RESOLVE_IDENTIFIER_BYTES;
    use sn_lsp::server::MAX_FILE_OPERATIONS;

    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let oversized = "x".repeat(MAX_RESOLVE_IDENTIFIER_BYTES + 16);
    for method in ["codeAction/resolve", "workspaceSymbol/resolve"] {
        let non_obj = json::parse_json(
            &server.handle_message(&json::to_json_string(&request(1, method, Json::Null)))[0],
        )?;
        assert_eq!(non_obj.get("result"), Some(&Json::Null));

        let payload = Json::obj([(
            "data",
            Json::obj([
                ("uri", Json::s("file:///tmp/missing.sn")),
                ("code", Json::s(&oversized)),
                ("name", Json::s(&oversized)),
            ]),
        )]);
        let resp = json::parse_json(
            &server.handle_message(&json::to_json_string(&request(2, method, payload)))[0],
        )?;
        let res = resp.get("result").ok_or("missing resolve result")?;
        assert!(res.get("edit").is_none());
        assert!(res.get("location").is_none());
    }

    let mut bad_files: Vec<Json> = (0..(MAX_FILE_OPERATIONS + 20))
        .map(|i| {
            Json::obj([
                ("oldUri", Json::s(format!("file:///tmp/same_{i}.sn"))),
                ("newUri", Json::s(format!("file:///tmp/same_{i}.sn"))),
            ])
        })
        .collect();
    bad_files.push(Json::obj([
        ("oldUri", Json::s("file:///tmp/\u{202E}evil.sn")),
        ("newUri", Json::s("file:///tmp/good.sn")),
    ]));
    bad_files.push(Json::obj([
        ("oldUri", Json::s("file:///tmp/123bad.sn")),
        ("newUri", Json::s("file:///tmp/fn.sn")),
    ]));
    let wr_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&request(
            3,
            "workspace/willRenameFiles",
            Json::obj([("files", Json::Array(bad_files))]),
        )))[0],
    )?;
    assert_eq!(wr_resp.get("result"), Some(&Json::Null));

    let mon_resp = json::parse_json(
        &server.handle_message(&json::to_json_string(&request(
            4,
            "textDocument/moniker",
            Json::obj([
                (
                    "textDocument",
                    Json::obj([("uri", Json::s("file:///tmp/missing.sn"))]),
                ),
                (
                    "position",
                    Json::obj([("line", Json::Number(0)), ("character", Json::Number(0))]),
                ),
            ]),
        )))[0],
    )?;
    assert_eq!(
        mon_resp
            .get("result")
            .and_then(Json::as_array)
            .map(<[_]>::len),
        Some(0)
    );
    Ok(())
}
