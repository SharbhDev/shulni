//! Regression tests: LSP `character` columns follow the negotiated position encoding.
//!
//! A client that offers no encoding gets `utf-16`. A client that offers `utf-8` gets byte
//! columns. Non-ASCII text before a symbol on the same line must not move its range.

use sn_lsp::LspServer;
use sn_lsp::json::{self, Json};
use srx_sn::ir::TargetProfile;

const URI: &str = "file:///tmp/sn-lsp-position-encoding.sn";
const TEXT: &str = "fn f(ab: I32) -> I32 {\n    let s: Str = \"é😀\"; ab + 1\n}\n";

fn send(server: &mut LspServer, msg: &Json) -> Result<Vec<Json>, String> {
    server
        .handle_message(&json::to_json_string(msg))
        .iter()
        .map(|raw| json::parse_json(raw))
        .collect()
}

fn request(id: i64, method: &str, params: Json) -> Json {
    Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", Json::Number(id)),
        ("method", Json::s(method)),
        ("params", params),
    ])
}

fn position(line: i64, character: i64) -> Json {
    Json::obj([
        ("line", Json::Number(line)),
        ("character", Json::Number(character)),
    ])
}

/// Starts a session whose client offers `encodings`, opens [`TEXT`], and returns the
/// advertised `positionEncoding`.
fn start(server: &mut LspServer, encodings: &[&str]) -> Result<Option<String>, String> {
    let capabilities = if encodings.is_empty() {
        Json::obj([])
    } else {
        Json::obj([(
            "general",
            Json::obj([(
                "positionEncodings",
                Json::Array(encodings.iter().map(|e| Json::s(*e)).collect()),
            )]),
        )])
    };
    let init = send(
        server,
        &request(1, "initialize", Json::obj([("capabilities", capabilities)])),
    )?;
    let advertised = init
        .first()
        .and_then(|r| {
            r.get("result")?
                .get("capabilities")?
                .get("positionEncoding")
        })
        .and_then(Json::as_str)
        .map(str::to_owned);
    send(
        server,
        &Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didOpen")),
            (
                "params",
                Json::obj([(
                    "textDocument",
                    Json::obj([
                        ("uri", Json::s(URI)),
                        ("version", Json::Number(1)),
                        ("text", Json::s(TEXT)),
                    ]),
                )]),
            ),
        ]),
    )?;
    Ok(advertised)
}

/// Returns the rename edit ranges as `(line, start_character, end_character)`.
fn rename_ranges(
    server: &mut LspServer,
    line: i64,
    character: i64,
) -> Result<Vec<(i64, i64, i64)>, String> {
    let reply = send(
        server,
        &request(
            2,
            "textDocument/rename",
            Json::obj([
                ("textDocument", Json::obj([("uri", Json::s(URI))])),
                ("position", position(line, character)),
                ("newName", Json::s("value")),
            ]),
        ),
    )?;
    let edits = reply
        .first()
        .and_then(|r| r.get("result")?.get("changes")?.get(URI)?.as_array())
        .ok_or("missing rename edits")?;
    Ok(edits
        .iter()
        .filter_map(|e| {
            let range = e.get("range")?;
            let start = range.get("start")?;
            let end = range.get("end")?;
            Some((
                start.get("line")?.as_i64()?,
                start.get("character")?.as_i64()?,
                end.get("character")?.as_i64()?,
            ))
        })
        .collect())
}

#[test]
fn rename_after_non_ascii_string_uses_utf16_columns_by_default() -> Result<(), String> {
    // Given: a client that offers no position encoding.
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let advertised = start(&mut server, &[])?;

    // When: the client renames `ab` from its use after "é😀" (UTF-16 column 25).
    let ranges = rename_ranges(&mut server, 1, 25)?;

    // Then: the server uses UTF-16, and the second edit covers `ab` at UTF-16 columns 24..26.
    assert_eq!(ranges, vec![(0, 5, 7), (1, 24, 26)]);
    assert_eq!(advertised.as_deref(), Some("utf-16"));
    Ok(())
}

#[test]
fn rename_after_non_ascii_string_uses_byte_columns_when_client_offers_utf8() -> Result<(), String> {
    // Given: a client that offers `utf-8` after `utf-16`.
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    let advertised = start(&mut server, &["utf-16", "utf-8"])?;

    // When: the client renames `ab` from its use after "é😀" (byte column 28).
    let ranges = rename_ranges(&mut server, 1, 28)?;

    // Then: the server uses UTF-8, and the second edit covers `ab` at byte columns 27..29.
    assert_eq!(advertised.as_deref(), Some("utf-8"));
    assert_eq!(ranges, vec![(0, 5, 7), (1, 27, 29)]);
    Ok(())
}

#[test]
fn incremental_change_after_non_ascii_string_edits_utf16_range() -> Result<(), String> {
    // Given: a default client and the open document.
    let mut server = LspServer::new(TargetProfile::HostOsSlab);
    start(&mut server, &[])?;

    // When: the client replaces `ab` (UTF-16 columns 24..26 on line 1) with `$`.
    let change = Json::obj([
        (
            "range",
            Json::obj([("start", position(1, 24)), ("end", position(1, 26))]),
        ),
        ("text", Json::s("$")),
    ]);
    let published = send(
        &mut server,
        &Json::obj([
            ("jsonrpc", Json::s("2.0")),
            ("method", Json::s("textDocument/didChange")),
            (
                "params",
                Json::obj([
                    (
                        "textDocument",
                        Json::obj([("uri", Json::s(URI)), ("version", Json::Number(2))]),
                    ),
                    ("contentChanges", Json::Array(vec![change])),
                ]),
            ),
        ]),
    )?;

    // Then: the `$` replaces `ab`, and its lexer diagnostic starts at UTF-16 column 24.
    let diags = published
        .first()
        .and_then(|n| n.get("params")?.get("diagnostics")?.as_array())
        .ok_or("missing diagnostics")?;
    let lex = diags
        .iter()
        .find(|d| d.get("code").and_then(Json::as_str) == Some("LEX_BAD_CHAR"))
        .ok_or("missing LEX_BAD_CHAR")?;
    let start = lex.get("range").and_then(|r| r.get("start"));
    assert_eq!(
        start.and_then(|s| s.get("line")).and_then(Json::as_i64),
        Some(1)
    );
    assert_eq!(
        start
            .and_then(|s| s.get("character"))
            .and_then(Json::as_i64),
        Some(24)
    );
    Ok(())
}

#[test]
fn type_definition_and_call_hierarchy_follow_negotiated_position_encoding() -> Result<(), String> {
    let src = "pub struct Cfg { v: I32 }\nfn helper(c: &Cfg) -> I32 ! {} { c.v }\npub fn entry(c: &Cfg) -> I32 ! {} {\n    let s: Str = \"é😀\"; helper(c)\n}\n";
    let uri = "file:///tmp/sn-lsp-ch-pos.sn";
    for (offered, expected_enc, expected_call_col, expected_end_col) in [
        (&[][..], "utf-16", 24, 30),
        (&["utf-8"][..], "utf-8", 27, 33),
        (&["utf-32"][..], "utf-16", 24, 30),
    ] {
        let mut server = LspServer::new(TargetProfile::HostOsSlab);
        let capabilities = if offered.is_empty() {
            Json::obj([])
        } else {
            Json::obj([(
                "general",
                Json::obj([(
                    "positionEncodings",
                    Json::Array(offered.iter().map(|e| Json::s(*e)).collect()),
                )]),
            )])
        };
        let init = send(
            &mut server,
            &request(1, "initialize", Json::obj([("capabilities", capabilities)])),
        )?;
        assert_eq!(
            init.first()
                .and_then(|r| {
                    r.get("result")?
                        .get("capabilities")?
                        .get("positionEncoding")
                })
                .and_then(Json::as_str),
            Some(expected_enc)
        );
        send(
            &mut server,
            &Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("method", Json::s("textDocument/didOpen")),
                (
                    "params",
                    Json::obj([(
                        "textDocument",
                        Json::obj([
                            ("uri", Json::s(uri)),
                            ("version", Json::Number(1)),
                            ("text", Json::s(src)),
                        ]),
                    )]),
                ),
            ]),
        )?;

        // Prepare callHierarchy on `entry` definition and check outgoing `fromRanges`.
        let prep = send(
            &mut server,
            &request(
                2,
                "textDocument/prepareCallHierarchy",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("position", position(2, 7)),
                ]),
            ),
        )?;
        let item = prep
            .first()
            .and_then(|r| r.get("result")?.as_array()?.first().cloned())
            .ok_or("missing prepareCallHierarchy item")?;
        let sel_start = item
            .get("selectionRange")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("character"))
            .and_then(Json::as_i64);
        assert_eq!(sel_start, Some(7));

        let out = send(
            &mut server,
            &request(
                3,
                "callHierarchy/outgoingCalls",
                Json::obj([("item", item)]),
            ),
        )?;
        let first_range = out
            .first()
            .and_then(|r| {
                r.get("result")?
                    .as_array()?
                    .first()?
                    .get("fromRanges")?
                    .as_array()?
                    .first()
            })
            .ok_or("missing outgoing fromRanges")?;
        assert_eq!(
            first_range
                .get("start")
                .and_then(|s| s.get("character"))
                .and_then(Json::as_i64),
            Some(expected_call_col)
        );
        assert_eq!(
            first_range
                .get("end")
                .and_then(|s| s.get("character"))
                .and_then(Json::as_i64),
            Some(expected_end_col)
        );

        // typeDefinition on `c` inside `helper(c)` after non-ASCII text resolves to `Cfg`.
        let td = send(
            &mut server,
            &request(
                4,
                "textDocument/typeDefinition",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("position", position(3, expected_end_col + 1)),
                ]),
            ),
        )?;
        let td_line = td.first().and_then(|r| {
            r.get("result")?
                .get("range")?
                .get("start")?
                .get("line")?
                .as_i64()
        });
        assert_eq!(td_line, Some(0));

        // selectionRange on `helper` after non-ASCII string follows negotiated encoding.
        let sr = send(
            &mut server,
            &request(
                5,
                "textDocument/selectionRange",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    (
                        "positions",
                        Json::Array(vec![position(3, expected_call_col + 1)]),
                    ),
                ]),
            ),
        )?;
        let sr_range = sr
            .first()
            .and_then(|r| r.get("result")?.as_array()?.first()?.get("range"))
            .ok_or("missing selectionRange entry")?;
        assert_eq!(
            sr_range
                .get("start")
                .and_then(|s| s.get("character"))
                .and_then(Json::as_i64),
            Some(expected_call_col)
        );
        assert_eq!(
            sr_range
                .get("end")
                .and_then(|s| s.get("character"))
                .and_then(Json::as_i64),
            Some(expected_end_col)
        );
    }
    Ok(())
}

#[test]
fn code_lens_follows_negotiated_position_encoding() -> Result<(), String> {
    // Non-ASCII const literal precedes `pub fn entry` on line 0.
    let src = "const _S: Str = \"é😀\"; pub fn entry() -> I32 ! {} { 1 }\n";
    let uri = "file:///tmp/sn-lsp-cl-pos.sn";
    // Prefix `const _S: Str = "` = 17 ASCII, `é` = 1/2 (u16/u8), `😀` = 2/4, `"; pub fn ` = 10 ASCII.
    for (offered, expected_enc, expected_col) in
        [(&[][..], "utf-16", 30), (&["utf-8"][..], "utf-8", 33)]
    {
        let mut server = LspServer::new(TargetProfile::HostOsSlab);
        let capabilities = if offered.is_empty() {
            Json::obj([])
        } else {
            Json::obj([(
                "general",
                Json::obj([(
                    "positionEncodings",
                    Json::Array(offered.iter().map(|e| Json::s(*e)).collect()),
                )]),
            )])
        };
        let init = send(
            &mut server,
            &request(1, "initialize", Json::obj([("capabilities", capabilities)])),
        )?;
        assert_eq!(
            init.first()
                .and_then(|r| {
                    r.get("result")?
                        .get("capabilities")?
                        .get("positionEncoding")
                })
                .and_then(Json::as_str),
            Some(expected_enc)
        );
        send(
            &mut server,
            &Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("method", Json::s("textDocument/didOpen")),
                (
                    "params",
                    Json::obj([(
                        "textDocument",
                        Json::obj([
                            ("uri", Json::s(uri)),
                            ("version", Json::Number(1)),
                            ("text", Json::s(src)),
                        ]),
                    )]),
                ),
            ]),
        )?;
        let res = send(
            &mut server,
            &request(
                2,
                "textDocument/codeLens",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
            ),
        )?;
        let lens = res
            .first()
            .and_then(|r| r.get("result")?.as_array()?.first())
            .ok_or("missing codeLens item")?;
        assert_eq!(
            lens.get("range")
                .and_then(|r| r.get("start"))
                .and_then(|s| s.get("character"))
                .and_then(Json::as_i64),
            Some(expected_col)
        );
        assert_eq!(
            lens.get("command")
                .and_then(|c| c.get("arguments"))
                .and_then(Json::as_array)
                .and_then(|a| a.get(1))
                .and_then(|p| p.get("character"))
                .and_then(Json::as_i64),
            Some(expected_col)
        );
    }
    Ok(())
}

#[test]
fn linked_editing_range_follows_negotiated_position_encoding() -> Result<(), String> {
    let src = "fn f(ab: I32) -> I32 ! {} {\n    let s: Str = \"é😀\"; ab + 1\n}\n";
    let uri = "file:///tmp/sn-lsp-le-pos.sn";
    for (offered, expected_enc, expected_col, expected_end) in [
        (&[][..], "utf-16", 24, 26),
        (&["utf-8"][..], "utf-8", 27, 29),
    ] {
        let mut server = LspServer::new(TargetProfile::HostOsSlab);
        let capabilities = if offered.is_empty() {
            Json::obj([])
        } else {
            Json::obj([(
                "general",
                Json::obj([(
                    "positionEncodings",
                    Json::Array(offered.iter().map(|e| Json::s(*e)).collect()),
                )]),
            )])
        };
        let init = send(
            &mut server,
            &request(1, "initialize", Json::obj([("capabilities", capabilities)])),
        )?;
        assert_eq!(
            init.first()
                .and_then(|r| {
                    r.get("result")?
                        .get("capabilities")?
                        .get("positionEncoding")
                })
                .and_then(Json::as_str),
            Some(expected_enc)
        );
        send(
            &mut server,
            &Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("method", Json::s("textDocument/didOpen")),
                (
                    "params",
                    Json::obj([(
                        "textDocument",
                        Json::obj([
                            ("uri", Json::s(uri)),
                            ("version", Json::Number(1)),
                            ("text", Json::s(src)),
                        ]),
                    )]),
                ),
            ]),
        )?;
        let res = send(
            &mut server,
            &request(
                2,
                "textDocument/linkedEditingRange",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("position", position(1, expected_col + 1)),
                ]),
            ),
        )?;
        let ranges = res
            .first()
            .and_then(|r| r.get("result")?.get("ranges")?.as_array())
            .ok_or("missing linkedEditingRange ranges")?;
        assert_eq!(ranges.len(), 2);
        assert_eq!(
            ranges[1]
                .get("start")
                .and_then(|s| s.get("character"))
                .and_then(Json::as_i64),
            Some(expected_col)
        );
        assert_eq!(
            ranges[1]
                .get("end")
                .and_then(|e| e.get("character"))
                .and_then(Json::as_i64),
            Some(expected_end)
        );
    }
    Ok(())
}

#[test]
fn type_hierarchy_and_semantic_tokens_range_follow_negotiated_position_encoding()
-> Result<(), String> {
    let src = "const _S: Str = \"é😀\"; pub interface Drawable { fn draw() -> U32 ! {} }\n";
    let uri = "file:///tmp/sn-lsp-th-pos.sn";
    // `const _S: Str = "` (17) + `é` (1/2) + `😀` (2/4) + `"; pub interface ` (17).
    for (offered, expected_enc, expected_start, expected_end) in [
        (&[][..], "utf-16", 37, 45),
        (&["utf-8"][..], "utf-8", 40, 48),
    ] {
        let mut server = LspServer::new(TargetProfile::HostOsSlab);
        assert_eq!(start(&mut server, offered)?.as_deref(), Some(expected_enc));
        send(
            &mut server,
            &Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("method", Json::s("textDocument/didOpen")),
                (
                    "params",
                    Json::obj([(
                        "textDocument",
                        Json::obj([
                            ("uri", Json::s(uri)),
                            ("version", Json::Number(1)),
                            ("text", Json::s(src)),
                        ]),
                    )]),
                ),
            ]),
        )?;
        let prep = send(
            &mut server,
            &request(
                2,
                "textDocument/prepareTypeHierarchy",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("position", position(0, expected_start + 1)),
                ]),
            ),
        )?;
        let item = prep
            .first()
            .and_then(|r| r.get("result")?.as_array()?.first())
            .ok_or("missing TypeHierarchyItem")?;
        assert_eq!(
            item.get("selectionRange")
                .and_then(|r| r.get("start"))
                .and_then(|s| s.get("character"))
                .and_then(Json::as_i64),
            Some(expected_start)
        );
        assert_eq!(
            item.get("selectionRange")
                .and_then(|r| r.get("end"))
                .and_then(|e| e.get("character"))
                .and_then(Json::as_i64),
            Some(expected_end)
        );

        let tok_res = send(
            &mut server,
            &request(
                3,
                "textDocument/semanticTokens/range",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    (
                        "range",
                        Json::obj([
                            ("start", position(0, expected_start)),
                            ("end", position(0, expected_end)),
                        ]),
                    ),
                ]),
            ),
        )?;
        let data = tok_res
            .first()
            .and_then(|r| r.get("result")?.get("data")?.as_array())
            .ok_or("missing semanticTokens/range data")?;
        assert_eq!(
            data.len(),
            5,
            "expected single Drawable token, got {data:?}"
        );
        assert_eq!(data[0].as_i64(), Some(0));
        assert_eq!(data[1].as_i64(), Some(expected_start));
        assert_eq!(data[2].as_i64(), Some(8));
        assert_eq!(data[3].as_i64(), Some(1));
    }
    Ok(())
}

#[test]
fn completion_and_declaration_follow_negotiated_position_encoding() -> Result<(), String> {
    let src = "\
const _S: Str = \"é😀\"; pub interface Drawable { fn draw(x: U32) -> U32 ! {} }
pub struct Canvas { v: U32 }
impl Drawable for Canvas {
    pub fn draw(x: U32) -> U32 ! {} {
        x + 1
    }
}
pub fn use_draw(c: &Canvas) -> U32 ! {} {
    let _p: Str = \"é😀\"; c.draw(1)
}
";
    let uri = "file:///tmp/sn-lsp-cd-pos.sn";
    // Line 0: `const _S: Str = "` (17) + `é` (1/2) + `😀` (2/4) + `"; pub interface Drawable { fn ` (31) = 51/54.
    // Line 8: `    let _p: Str = "` (19) + `é` (1/2) + `😀` (2/4) + `"; c.` (5) = 27/30.
    for (offered, expected_enc, iface_col, call_col) in [
        (&[][..], "utf-16", 51, 27),
        (&["utf-8"][..], "utf-8", 54, 30),
    ] {
        let mut server = LspServer::new(TargetProfile::HostOsSlab);
        assert_eq!(start(&mut server, offered)?.as_deref(), Some(expected_enc));
        send(
            &mut server,
            &Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("method", Json::s("textDocument/didOpen")),
                (
                    "params",
                    Json::obj([(
                        "textDocument",
                        Json::obj([
                            ("uri", Json::s(uri)),
                            ("version", Json::Number(1)),
                            ("text", Json::s(src)),
                        ]),
                    )]),
                ),
            ]),
        )?;
        let comp = send(
            &mut server,
            &request(
                2,
                "textDocument/completion",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("position", position(8, call_col)),
                ]),
            ),
        )?;
        let labels: Vec<&str> = comp
            .first()
            .and_then(|r| r.get("result")?.as_array())
            .ok_or("missing completion array")?
            .iter()
            .filter_map(|c| c.get("label")?.as_str())
            .collect();
        assert!(
            labels.contains(&"v") && labels.contains(&"draw"),
            "expected Canvas members after non-ASCII string ({expected_enc}), got {labels:?}"
        );

        let decl = send(
            &mut server,
            &request(
                3,
                "textDocument/declaration",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("position", position(8, call_col + 1)),
                ]),
            ),
        )?;
        let start_pos = decl
            .first()
            .and_then(|r| r.get("result")?.get("range")?.get("start"))
            .ok_or("missing declaration range start")?;
        assert_eq!(start_pos.get("line").and_then(Json::as_i64), Some(0));
        assert_eq!(
            start_pos.get("character").and_then(Json::as_i64),
            Some(iface_col)
        );
    }
    Ok(())
}

#[test]
fn semantic_tokens_delta_follows_negotiated_position_encoding() -> Result<(), String> {
    let src = "const _S: Str = \"é😀\"; pub fn go() -> U32 ! {} { 1 }\n";
    let uri = "file:///tmp/sn-lsp-st-delta-pos.sn";
    // `const _S: Str = "` (17) + `é` (1/2) + `😀` (2/4) + `"; pub fn ` (10) = 30/33.
    for (offered, expected_enc, expected_col) in
        [(&[][..], "utf-16", 30), (&["utf-8"][..], "utf-8", 33)]
    {
        let mut server = LspServer::new(TargetProfile::HostOsSlab);
        assert_eq!(start(&mut server, offered)?.as_deref(), Some(expected_enc));
        send(
            &mut server,
            &Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("method", Json::s("textDocument/didOpen")),
                (
                    "params",
                    Json::obj([(
                        "textDocument",
                        Json::obj([
                            ("uri", Json::s(uri)),
                            ("version", Json::Number(1)),
                            ("text", Json::s(src)),
                        ]),
                    )]),
                ),
            ]),
        )?;
        let full1 = send(
            &mut server,
            &request(
                2,
                "textDocument/semanticTokens/full",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
            ),
        )?;
        let rid1 = full1[0]
            .get("result")
            .and_then(|r| r.get("resultId"))
            .and_then(Json::as_str)
            .ok_or("missing resultId")?
            .to_owned();
        let mut data1: Vec<i64> = full1[0]
            .get("result")
            .and_then(|r| r.get("data"))
            .and_then(Json::as_array)
            .ok_or("missing data")?
            .iter()
            .filter_map(Json::as_i64)
            .collect();

        // Rename `go` -> `run` at negotiated column.
        send(
            &mut server,
            &Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("method", Json::s("textDocument/didChange")),
                (
                    "params",
                    Json::obj([
                        (
                            "textDocument",
                            Json::obj([("uri", Json::s(uri)), ("version", Json::Number(2))]),
                        ),
                        (
                            "contentChanges",
                            Json::Array(vec![Json::obj([
                                (
                                    "range",
                                    Json::obj([
                                        ("start", position(0, expected_col)),
                                        ("end", position(0, expected_col + 2)),
                                    ]),
                                ),
                                ("text", Json::s("run")),
                            ])]),
                        ),
                    ]),
                ),
            ]),
        )?;
        let delta = send(
            &mut server,
            &request(
                3,
                "textDocument/semanticTokens/full/delta",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("previousResultId", Json::s(&rid1)),
                ]),
            ),
        )?;
        let edits = delta[0]
            .get("result")
            .and_then(|r| r.get("edits"))
            .and_then(Json::as_array)
            .ok_or("missing delta edits")?;
        assert_eq!(edits.len(), 1);
        for edit in edits {
            let st = edit.get("start").and_then(Json::as_i64).unwrap_or(0) as usize;
            let del = edit.get("deleteCount").and_then(Json::as_i64).unwrap_or(0) as usize;
            let ins: Vec<i64> = edit
                .get("data")
                .and_then(Json::as_array)
                .map(|a| a.iter().filter_map(Json::as_i64).collect())
                .unwrap_or_default();
            data1.splice(st..st + del, ins);
        }
        let full2 = send(
            &mut server,
            &request(
                4,
                "textDocument/semanticTokens/full",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
            ),
        )?;
        let data2: Vec<i64> = full2[0]
            .get("result")
            .and_then(|r| r.get("data"))
            .and_then(Json::as_array)
            .ok_or("missing full2 data")?
            .iter()
            .filter_map(Json::as_i64)
            .collect();
        assert_eq!(data1, data2);
    }
    Ok(())
}

#[test]
fn on_type_formatting_brace_follows_negotiated_position_encoding() -> Result<(), String> {
    let src = "const _S: Str = \"é😀\"; pub fn go() -> U32 ! {}{1}";
    let uri = "file:///tmp/sn-lsp-ot-pos.sn";
    // `const _S: Str = "` (17) + `é` (1/2) + `😀` (2/4) + `"; pub fn go() -> U32 ! {}{1}` (29) = 49/52.
    for (offered, expected_enc, expected_end) in
        [(&[][..], "utf-16", 49), (&["utf-8"][..], "utf-8", 52)]
    {
        let mut server = LspServer::new(TargetProfile::HostOsSlab);
        assert_eq!(start(&mut server, offered)?.as_deref(), Some(expected_enc));
        send(
            &mut server,
            &Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("method", Json::s("textDocument/didOpen")),
                (
                    "params",
                    Json::obj([(
                        "textDocument",
                        Json::obj([
                            ("uri", Json::s(uri)),
                            ("version", Json::Number(1)),
                            ("text", Json::s(src)),
                        ]),
                    )]),
                ),
            ]),
        )?;
        let resp = send(
            &mut server,
            &request(
                2,
                "textDocument/onTypeFormatting",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("position", position(0, expected_end)),
                    ("ch", Json::s("}")),
                ]),
            ),
        )?;
        let edit = resp[0]
            .get("result")
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .ok_or("missing onTypeFormatting edit")?;
        assert_eq!(
            edit.get("range")
                .and_then(|r| r.get("end"))
                .and_then(|e| e.get("character"))
                .and_then(Json::as_i64),
            Some(expected_end)
        );
    }
    Ok(())
}

#[test]
fn resolve_providers_preserve_utf16_and_utf8_positions() -> Result<(), String> {
    let src = "const _S: Str = \"é😀\"; pub fn go() -> U32 ! {} { 1 }\n";
    let uri = "file:///tmp/sn-lsp-resolve-pos.sn";
    // `const _S: Str = "` (17) + `é` (1/2) + `😀` (2/4) + `"; pub fn ` (10) = 30/33.
    // End of line: `const _S: Str = "` (17) + `é` (1/2) + `😀` (2/4) + `"; pub fn go() -> U32 ! {} { 1 }` (32) = 52/55.
    for (offered, expected_enc, expected_fn_col, expected_hint_col) in [
        (&[][..], "utf-16", 30, 52),
        (&["utf-8"][..], "utf-8", 33, 55),
    ] {
        let mut server = LspServer::new(TargetProfile::HostOsSlab);
        assert_eq!(start(&mut server, offered)?.as_deref(), Some(expected_enc));
        send(
            &mut server,
            &Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("method", Json::s("textDocument/didOpen")),
                (
                    "params",
                    Json::obj([(
                        "textDocument",
                        Json::obj([
                            ("uri", Json::s(uri)),
                            ("version", Json::Number(1)),
                            ("text", Json::s(src)),
                        ]),
                    )]),
                ),
            ]),
        )?;
        let hints = send(
            &mut server,
            &request(
                2,
                "textDocument/inlayHint",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
            ),
        )?;
        let hint = hints[0]
            .get("result")
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .ok_or("missing inlayHint")?;
        let hint_res = send(&mut server, &request(3, "inlayHint/resolve", hint.clone()))?;
        assert_eq!(
            hint_res[0]
                .get("result")
                .and_then(|r| r.get("position"))
                .and_then(|p| p.get("character"))
                .and_then(Json::as_i64),
            Some(expected_hint_col)
        );
        assert!(
            hint_res[0]
                .get("result")
                .and_then(|r| r.get("tooltip"))
                .and_then(|t| t.get("value"))
                .and_then(Json::as_str)
                .is_some_and(|v| v.contains("fn go"))
        );

        let lenses = send(
            &mut server,
            &request(
                4,
                "textDocument/codeLens",
                Json::obj([("textDocument", Json::obj([("uri", Json::s(uri))]))]),
            ),
        )?;
        let lens = lenses[0]
            .get("result")
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .ok_or("missing codeLens")?;
        let stripped = match lens.clone() {
            Json::Object(mut m) => {
                m.remove("command");
                Json::Object(m)
            }
            other => other,
        };
        let lens_res = send(&mut server, &request(5, "codeLens/resolve", stripped))?;
        assert_eq!(
            lens_res[0]
                .get("result")
                .and_then(|r| r.get("range"))
                .and_then(|rg| rg.get("start"))
                .and_then(|s| s.get("character"))
                .and_then(Json::as_i64),
            Some(expected_fn_col)
        );
        assert_eq!(
            lens_res[0]
                .get("result")
                .and_then(|r| r.get("command"))
                .and_then(|c| c.get("arguments"))
                .and_then(Json::as_array)
                .and_then(|a| a.get(1))
                .and_then(|p| p.get("character"))
                .and_then(Json::as_i64),
            Some(expected_fn_col)
        );
    }
    Ok(())
}

#[test]
fn will_rename_files_and_workspace_symbol_resolve_follow_position_encoding() -> Result<(), String> {
    let helper_uri = "file:///tmp/sn-lsp-wr-pos/helper.sn";
    let new_uri = "file:///tmp/sn-lsp-wr-pos/math_util.sn";
    let main_uri = "file:///tmp/sn-lsp-wr-pos/main.sn";
    let helper_src = "const _S: Str = \"é😀\"; pub fn calc(x: U32) -> U32 ! {} { x }\n";
    let main_src = "use helper::calc\nconst _S: Str = \"é😀\"; pub fn go(x: U32) -> U32 ! {} { helper::calc(x) }\n";
    // helper.sn: `const _S: Str = "` (17) + `é` (1/2) + `😀` (2/4) + `"; ` (3) = 23/26 (`pub fn calc` decl span).
    // main.sn line 1: `const _S: Str = "` (17) + `é` (1/2) + `😀` (2/4) + `"; pub fn go(x: U32) -> U32 ! {} { ` (35) = 55/58.
    for (offered, expected_enc, expected_calc_col, expected_qual_col) in [
        (&[][..], "utf-16", 23, 55),
        (&["utf-8"][..], "utf-8", 26, 58),
    ] {
        let mut server = LspServer::new(TargetProfile::HostOsSlab);
        assert_eq!(start(&mut server, offered)?.as_deref(), Some(expected_enc));
        for (uri, text) in [(helper_uri, helper_src), (main_uri, main_src)] {
            send(
                &mut server,
                &Json::obj([
                    ("jsonrpc", Json::s("2.0")),
                    ("method", Json::s("textDocument/didOpen")),
                    (
                        "params",
                        Json::obj([(
                            "textDocument",
                            Json::obj([
                                ("uri", Json::s(uri)),
                                ("version", Json::Number(1)),
                                ("text", Json::s(text)),
                            ]),
                        )]),
                    ),
                ]),
            )?;
        }

        let wr = send(
            &mut server,
            &request(
                2,
                "workspace/willRenameFiles",
                Json::obj([(
                    "files",
                    Json::Array(vec![Json::obj([
                        ("oldUri", Json::s(helper_uri)),
                        ("newUri", Json::s(new_uri)),
                    ])]),
                )]),
            ),
        )?;
        let edits = wr[0]
            .get("result")
            .and_then(|r| r.get("changes"))
            .and_then(|c| c.get(main_uri))
            .and_then(Json::as_array)
            .ok_or("missing willRenameFiles edits")?;
        assert_eq!(edits.len(), 2);
        assert_eq!(
            edits[1]
                .get("range")
                .and_then(|r| r.get("start"))
                .and_then(|s| s.get("character"))
                .and_then(Json::as_i64),
            Some(expected_qual_col)
        );

        let syms = send(
            &mut server,
            &request(
                2,
                "workspace/symbol",
                Json::obj([("query", Json::s("calc"))]),
            ),
        )?;
        let sym = syms[0]
            .get("result")
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .ok_or("missing calc workspace symbol")?;
        let stripped = match sym.clone() {
            Json::Object(mut m) => {
                m.remove("location");
                Json::Object(m)
            }
            other => other,
        };
        let resolved = send(
            &mut server,
            &request(3, "workspaceSymbol/resolve", stripped),
        )?;
        assert_eq!(
            resolved[0]
                .get("result")
                .and_then(|r| r.get("location"))
                .and_then(|l| l.get("range"))
                .and_then(|r| r.get("start"))
                .and_then(|s| s.get("character"))
                .and_then(Json::as_i64),
            Some(expected_calc_col)
        );
    }
    Ok(())
}

#[test]
fn will_save_wait_until_follows_negotiated_position_encoding() -> Result<(), String> {
    let uri = "file:///tmp/sn-lsp-wswu-pos.sn";
    let src = "use z::B\nuse a::A\npub fn f() -> U32 ! {} { 1 }\n";
    for (offered, expected_enc) in [(&[][..], "utf-16"), (&["utf-8"][..], "utf-8")] {
        let mut server = LspServer::new(TargetProfile::HostOsSlab);
        assert_eq!(start(&mut server, offered)?.as_deref(), Some(expected_enc));
        send(
            &mut server,
            &Json::obj([
                ("jsonrpc", Json::s("2.0")),
                ("method", Json::s("textDocument/didOpen")),
                (
                    "params",
                    Json::obj([(
                        "textDocument",
                        Json::obj([
                            ("uri", Json::s(uri)),
                            ("version", Json::Number(1)),
                            ("text", Json::s(src)),
                        ]),
                    )]),
                ),
            ]),
        )?;
        let res = send(
            &mut server,
            &request(
                2,
                "textDocument/willSaveWaitUntil",
                Json::obj([
                    ("textDocument", Json::obj([("uri", Json::s(uri))])),
                    ("reason", Json::Number(1)),
                ]),
            ),
        )?;
        let edit = res[0]
            .get("result")
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .ok_or("missing willSaveWaitUntil edit")?;
        assert_eq!(
            edit.get("range")
                .and_then(|r| r.get("start"))
                .and_then(|s| s.get("line"))
                .and_then(Json::as_i64),
            Some(0)
        );
        assert_eq!(
            edit.get("range")
                .and_then(|r| r.get("start"))
                .and_then(|s| s.get("character"))
                .and_then(Json::as_i64),
            Some(0)
        );
        assert_eq!(
            edit.get("range")
                .and_then(|r| r.get("end"))
                .and_then(|e| e.get("line"))
                .and_then(Json::as_i64),
            Some(1)
        );
        assert_eq!(
            edit.get("range")
                .and_then(|r| r.get("end"))
                .and_then(|e| e.get("character"))
                .and_then(Json::as_i64),
            Some(8)
        );
    }
    Ok(())
}
