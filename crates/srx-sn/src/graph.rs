//! Content-addressed `BLAKE3` semantic graph shard and deterministic `.sn`/Git views (`RFC-H4`).
//!
//! Stores typed nodes inside `.srx-depot/graph-v1.shard` (`OQ-H4-1`), preserves `source_path`
//! layout on exported Git views (`OQ-H4-3`), rejects invisible BiDi/Tag Unicode (`SN-ASSURE-01`),
//! and uses zero external dependencies.

use crate::blake3::blake3_hex;
use crate::frontend::{self, Effect};
use crate::ir::{self, ContractKind, TargetProfile};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Current `GraphShardV1` format version.
pub const GRAPH_SCHEMA_VERSION: u32 = 1;
/// Header magic line for `.srx-depot/graph-v1.shard`.
pub const GRAPH_SHARD_MAGIC: &str = "SRX-GRAPH-V1";
/// Default shard filename inside `.srx-depot/` (`OQ-H4-1`).
pub const GRAPH_SHARD_FILENAME: &str = "graph-v1.shard";
/// Maximum accepted shard file size (`16 MiB`).
pub const MAX_GRAPH_SHARD_BYTES: usize = 16 * 1024 * 1024;
/// Maximum nodes permitted in one shard.
pub const MAX_GRAPH_NODES: usize = 16_384;

/// Node kind stored inside [`GraphShardV1`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GraphNodeKind {
    Module,
    Fn,
    Type,
    Contract,
    Proof,
    Decision,
}

fn scrub_graph_err_token(raw: &str) -> String {
    const MAX_ERR_TOKEN_BYTES: usize = 64;
    let scrubbed = crate::inspect::scrub_and_strip_terminal_escapes(raw).replace(['\n', '\t'], " ");
    if scrubbed.len() <= MAX_ERR_TOKEN_BYTES {
        return scrubbed;
    }
    let mut end = MAX_ERR_TOKEN_BYTES;
    while !scrubbed.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = scrubbed[..end].to_owned();
    out.push_str("...");
    out
}

impl GraphNodeKind {
    /// Returns the canonical serialized kind string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Module => "Module",
            Self::Fn => "Fn",
            Self::Type => "Type",
            Self::Contract => "Contract",
            Self::Proof => "Proof",
            Self::Decision => "Decision",
        }
    }

    /// Parses a canonical serialized kind string fail-closed.
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "Module" => Ok(Self::Module),
            "Fn" => Ok(Self::Fn),
            "Type" => Ok(Self::Type),
            "Contract" => Ok(Self::Contract),
            "Proof" => Ok(Self::Proof),
            "Decision" => Ok(Self::Decision),
            other => Err(format!(
                "invalid GraphNodeKind '{}'",
                scrub_graph_err_token(other)
            )),
        }
    }
}

/// Export format for deterministic semantic-graph projections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphExportFormat {
    Sn,
    Git,
}

impl GraphExportFormat {
    /// Parses CLI `--format sn|git`.
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "sn" => Ok(Self::Sn),
            "git" => Ok(Self::Git),
            other => Err(format!(
                "invalid graph export format '{}'; expected sn or git",
                scrub_graph_err_token(other)
            )),
        }
    }
}

/// One typed content-addressed node inside [`GraphShardV1`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphNodeV1 {
    pub node_blake3: String,
    pub kind: GraphNodeKind,
    pub name: String,
    pub source_path: Option<String>,
    pub ir_bytes: Vec<u8>,
    pub effect_row: Vec<String>,
    pub contract_digests: Vec<String>,
    pub proof_receipt_blake3: Option<String>,
    pub parent_nodes: Vec<String>,
}

/// One deterministic projected view file emitted by [`export_graph_views`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportedViewFile {
    pub rel_path: String,
    pub content: String,
}

/// Flat sorted canonical semantic graph shard (`OQ-H4-1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphShardV1 {
    pub schema_ver: u32,
    pub root_blake3: String,
    pub nodes: Vec<GraphNodeV1>,
}

/// Returns `true` when `text` contains Trojan Source BiDi controls, Unicode Tag characters,
/// NUL, or forbidden non-whitespace ASCII control characters (`SN-ASSURE-01`).
pub fn has_forbidden_invisible_or_bidi(text: &str) -> bool {
    text.chars().any(|ch| {
        crate::backend_common::is_bidi_or_invisible(ch)
            || (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
    })
}

fn is_lower_hex_64(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn effect_name(e: Effect) -> &'static str {
    match e {
        Effect::Alloc => "Alloc",
        Effect::BlockFfi => "BlockFfi",
        Effect::Entropy => "Entropy",
        Effect::Io => "Io",
        Effect::PqcKem => "PqcKem",
        Effect::PqcSign => "PqcSign",
        Effect::Task => "Task",
        Effect::Timer => "Timer",
    }
}

fn normalize_rel_source_path(raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() || has_forbidden_invisible_or_bidi(raw) {
        return Err("source path is empty or contains forbidden control/BiDi chars".to_owned());
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        return Err(format!(
            "source path '{}' must be relative",
            scrub_graph_err_token(raw)
        ));
    }
    let path = Path::new(&normalized);
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| "source path segment is not valid UTF-8".to_owned())?;
                if s.is_empty()
                    || s.trim() != s
                    || s.ends_with('.')
                    || s.ends_with(' ')
                    || crate::depot::is_windows_reserved_stem(s)
                {
                    return Err(format!(
                        "invalid source path segment '{}'",
                        scrub_graph_err_token(s)
                    ));
                }
                parts.push(s);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "source path '{}' contains forbidden traversal or root component",
                    scrub_graph_err_token(raw)
                ));
            }
        }
    }
    if parts.is_empty() {
        return Err(format!(
            "source path '{}' has no file segment",
            scrub_graph_err_token(raw)
        ));
    }
    Ok(parts.join("/"))
}

#[allow(clippy::too_many_arguments)]
fn compute_node_digest(
    kind: GraphNodeKind,
    name: &str,
    source_path: Option<&str>,
    ir_bytes: &[u8],
    effect_row: &[String],
    contract_digests: &[String],
    proof_receipt_blake3: Option<&str>,
    parent_nodes: &[String],
) -> String {
    let mut buf = Vec::with_capacity(256 + ir_bytes.len());
    let push_field = |out: &mut Vec<u8>, tag: &[u8], val: &[u8]| {
        out.extend_from_slice(tag);
        out.extend_from_slice(&(val.len() as u64).to_le_bytes());
        out.extend_from_slice(val);
    };
    push_field(&mut buf, b"k", kind.as_str().as_bytes());
    push_field(&mut buf, b"n", name.as_bytes());
    push_field(&mut buf, b"p", source_path.unwrap_or("").as_bytes());
    push_field(&mut buf, b"i", ir_bytes);
    for eff in effect_row {
        push_field(&mut buf, b"e", eff.as_bytes());
    }
    for cd in contract_digests {
        push_field(&mut buf, b"c", cd.as_bytes());
    }
    push_field(
        &mut buf,
        b"r",
        proof_receipt_blake3.unwrap_or("").as_bytes(),
    );
    for parent in parent_nodes {
        push_field(&mut buf, b"u", parent.as_bytes());
    }
    blake3_hex(&buf)
}

fn compute_root_digest(nodes: &[GraphNodeV1]) -> String {
    let mut buf = Vec::with_capacity(nodes.len() * 65 + 16);
    buf.extend_from_slice(GRAPH_SHARD_MAGIC.as_bytes());
    buf.push(b'\n');
    for n in nodes {
        buf.extend_from_slice(n.node_blake3.as_bytes());
        buf.push(b'\n');
    }
    blake3_hex(&buf)
}

#[allow(clippy::too_many_arguments)]
fn build_node(
    kind: GraphNodeKind,
    name: String,
    source_path: Option<String>,
    ir_bytes: Vec<u8>,
    mut effect_row: Vec<String>,
    mut contract_digests: Vec<String>,
    proof_receipt_blake3: Option<String>,
    mut parent_nodes: Vec<String>,
) -> GraphNodeV1 {
    effect_row.sort();
    effect_row.dedup();
    contract_digests.sort();
    contract_digests.dedup();
    parent_nodes.sort();
    parent_nodes.dedup();
    let node_blake3 = compute_node_digest(
        kind,
        &name,
        source_path.as_deref(),
        &ir_bytes,
        &effect_row,
        &contract_digests,
        proof_receipt_blake3.as_deref(),
        &parent_nodes,
    );
    GraphNodeV1 {
        node_blake3,
        kind,
        name,
        source_path,
        ir_bytes,
        effect_row,
        contract_digests,
        proof_receipt_blake3,
        parent_nodes,
    }
}

/// Parses, type-checks, and indexes one `.sn` source file into a canonical [`GraphShardV1`].
///
/// Rejects Trojan Source BiDi/Tag Unicode characters (`SN-ASSURE-01`) fail-closed.
pub fn index_source_to_graph(source_path: &str, src: &str) -> Result<GraphShardV1, String> {
    if has_forbidden_invisible_or_bidi(src) {
        return Err(
            "SN-ASSURE-01: source contains forbidden invisible, BiDi, Tag, or control characters"
                .to_owned(),
        );
    }
    let rel_path = normalize_rel_source_path(source_path)?;
    let ast = frontend::parse_module(&rel_path, src).map_err(|errs| {
        let msg = errs
            .first()
            .map(|d| {
                format!(
                    "[{}] {}",
                    d.code,
                    crate::inspect::scrub_secret_text(&d.message)
                )
            })
            .unwrap_or_else(|| "parse failed".to_owned());
        format!("graph index parse failed for '{rel_path}': {msg}")
    })?;
    let ir_mod =
        ir::lower_and_check_with_profile(&ast, src, TargetProfile::HOST).map_err(|errs| {
            let msg = errs
                .first()
                .map(|d| {
                    format!(
                        "[{}] {}",
                        d.code,
                        crate::inspect::scrub_secret_text(&d.message)
                    )
                })
                .unwrap_or_else(|| "check failed".to_owned());
            format!("graph index check failed for '{rel_path}': {msg}")
        })?;
    let canonical_sn = frontend::format_module(&ast);
    let mut nodes: Vec<GraphNodeV1> = Vec::new();
    let mut module_parents: Vec<String> = Vec::new();

    // Type nodes (structs and enums).
    for s in &ir_mod.structs {
        let ir_payload = format!("struct {} size={} align={}", s.name, s.size, s.align);
        let node = build_node(
            GraphNodeKind::Type,
            s.name.clone(),
            Some(rel_path.clone()),
            ir_payload.into_bytes(),
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
        );
        module_parents.push(node.node_blake3.clone());
        nodes.push(node);
    }
    for e in &ir_mod.enums {
        let variants: Vec<&str> = e.variants.iter().map(|v| v.name.as_str()).collect();
        let ir_payload = format!("enum {} variants=[{}]", e.name, variants.join(","));
        let node = build_node(
            GraphNodeKind::Type,
            e.name.clone(),
            Some(rel_path.clone()),
            ir_payload.into_bytes(),
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
        );
        module_parents.push(node.node_blake3.clone());
        nodes.push(node);
    }

    // Function and contract nodes.
    for f in &ir_mod.functions {
        let mut contract_digests = Vec::new();
        for (idx, c) in f.contracts.iter().enumerate() {
            let kind_label = match c.kind {
                ContractKind::Requires => "requires",
                ContractKind::Ensures => "ensures",
            };
            let cname = format!("{}::{kind_label}#{idx}", f.name);
            let cpayload = format!(
                "{kind_label}:{:?}:fallback={}",
                c.expr,
                c.fallback.is_some()
            );
            let cnode = build_node(
                GraphNodeKind::Contract,
                cname,
                Some(rel_path.clone()),
                cpayload.into_bytes(),
                Vec::new(),
                Vec::new(),
                None,
                Vec::new(),
            );
            contract_digests.push(cnode.node_blake3.clone());
            nodes.push(cnode);
        }
        let effs: Vec<String> = f
            .declared_effects
            .to_vec()
            .into_iter()
            .map(|e| effect_name(e).to_owned())
            .collect();
        let fn_payload = format!(
            "fn {} sig={} body={} contract={}",
            f.name, f.sig_hash, f.body_hash, f.contract_hash
        );
        let fnode = build_node(
            GraphNodeKind::Fn,
            f.name.clone(),
            Some(rel_path.clone()),
            fn_payload.into_bytes(),
            effs,
            contract_digests,
            None,
            Vec::new(),
        );
        module_parents.push(fnode.node_blake3.clone());
        nodes.push(fnode);
    }

    // Module node holding canonical formatted `.sn` source for deterministic round-trip export.
    let mod_name = Path::new(&rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("module")
        .to_owned();
    let mod_node = build_node(
        GraphNodeKind::Module,
        mod_name,
        Some(rel_path),
        canonical_sn.into_bytes(),
        Vec::new(),
        Vec::new(),
        None,
        module_parents,
    );
    nodes.push(mod_node);

    nodes.sort_by(|a, b| a.node_blake3.cmp(&b.node_blake3));
    nodes.dedup_by(|a, b| a.node_blake3 == b.node_blake3);
    if nodes.len() > MAX_GRAPH_NODES {
        return Err(format!(
            "graph node count {} exceeds {MAX_GRAPH_NODES}",
            nodes.len()
        ));
    }
    let root_blake3 = compute_root_digest(&nodes);
    Ok(GraphShardV1 {
        schema_ver: GRAPH_SCHEMA_VERSION,
        root_blake3,
        nodes,
    })
}

/// Projects deterministic `.sn` files or unified Git diffs from [`GraphShardV1`] (`OQ-H4-3`).
pub fn export_graph_views(
    shard: &GraphShardV1,
    format: GraphExportFormat,
) -> Result<Vec<ExportedViewFile>, String> {
    if shard.schema_ver != GRAPH_SCHEMA_VERSION {
        return Err(format!(
            "unsupported GraphShardV1 schema_ver {}",
            shard.schema_ver
        ));
    }
    let mut by_path: BTreeMap<String, String> = BTreeMap::new();
    for node in &shard.nodes {
        if node.kind != GraphNodeKind::Module {
            continue;
        }
        let rel_path = match node.source_path.as_deref() {
            Some(p) => normalize_rel_source_path(p)?,
            None => normalize_rel_source_path(&format!("{}.sn", node.name))?,
        };
        let text = String::from_utf8(node.ir_bytes.clone())
            .map_err(|e| format!("module node '{}' ir_bytes not UTF-8: {e}", node.name))?;
        if has_forbidden_invisible_or_bidi(&text) {
            return Err(format!(
                "SN-ASSURE-01: module node '{}' contains forbidden invisible/BiDi chars",
                node.name
            ));
        }
        let content = match format {
            GraphExportFormat::Sn => text,
            GraphExportFormat::Git => render_unified_added_diff(&rel_path, &text),
        };
        if by_path.insert(rel_path.clone(), content).is_some() {
            return Err(format!("duplicate module view path '{rel_path}'"));
        }
    }
    Ok(by_path
        .into_iter()
        .map(|(rel_path, content)| ExportedViewFile { rel_path, content })
        .collect())
}

fn render_unified_added_diff(rel_path: &str, text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::with_capacity(text.len() + 128);
    let _ = writeln!(out, "--- /dev/null");
    let _ = writeln!(out, "+++ b/{rel_path}");
    let _ = writeln!(out, "@@ -0,0 +1,{} @@", lines.len());
    for line in lines {
        let _ = writeln!(out, "+{line}");
    }
    out
}

/// Re-indexes exported `.sn` files and confirms byte-identical node and root `BLAKE3` hashes.
pub fn import_graph_check(shard: &GraphShardV1, files: &[ExportedViewFile]) -> Result<(), String> {
    if shard.schema_ver != GRAPH_SCHEMA_VERSION {
        return Err(format!(
            "unsupported GraphShardV1 schema_ver {}",
            shard.schema_ver
        ));
    }
    if files.is_empty() {
        return Err("graph import --check requires at least one .sn file".to_owned());
    }
    let mut combined: Vec<GraphNodeV1> = Vec::new();
    let mut seen_paths = BTreeSet::new();
    for file in files {
        let rel = normalize_rel_source_path(&file.rel_path)?;
        if !seen_paths.insert(rel.clone()) {
            return Err(format!("duplicate import file '{rel}'"));
        }
        let sub = index_source_to_graph(&rel, &file.content)?;
        combined.extend(sub.nodes);
    }
    combined.sort_by(|a, b| a.node_blake3.cmp(&b.node_blake3));
    combined.dedup_by(|a, b| a.node_blake3 == b.node_blake3);
    let recomputed_root = compute_root_digest(&combined);
    if recomputed_root != shard.root_blake3 {
        return Err(format!(
            "graph round-trip drift: expected root {}, got {recomputed_root}",
            shard.root_blake3
        ));
    }
    if combined.len() != shard.nodes.len() {
        return Err(format!(
            "graph node count mismatch: expected {}, got {}",
            shard.nodes.len(),
            combined.len()
        ));
    }
    for (expected, actual) in shard.nodes.iter().zip(combined.iter()) {
        if expected.node_blake3 != actual.node_blake3 {
            return Err(format!(
                "graph node drift: expected {}, got {}",
                expected.node_blake3, actual.node_blake3
            ));
        }
    }
    Ok(())
}

fn hex_encode_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode_bytes(raw: &str) -> Result<Vec<u8>, String> {
    if !raw.len().is_multiple_of(2) {
        return Err("ir_hex length must be even".to_owned());
    }
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let nib = |b: u8| -> Result<u8, String> {
        match b {
            b'0'..=b'9' => Ok(b - b'0'),
            b'a'..=b'f' => Ok(b - b'a' + 10),
            _ => Err("ir_hex must use lowercase hex only".to_owned()),
        }
    };
    let mut i = 0usize;
    while i < bytes.len() {
        out.push((nib(bytes[i])? << 4) | nib(bytes[i + 1])?);
        i += 2;
    }
    Ok(out)
}

fn escape_pipe_field(raw: &str) -> String {
    raw.replace('%', "%25")
        .replace('|', "%7C")
        .replace('\n', "%0A")
        .replace('\r', "%0D")
}

fn unescape_pipe_field(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '%' {
            let h1 = chars
                .next()
                .ok_or_else(|| "truncated % escape".to_owned())?;
            let h2 = chars
                .next()
                .ok_or_else(|| "truncated % escape".to_owned())?;
            let code = format!("{h1}{h2}");
            match code.as_str() {
                "25" => out.push('%'),
                "7C" => out.push('|'),
                "0A" => out.push('\n'),
                "0D" => out.push('\r'),
                other => {
                    return Err(format!(
                        "invalid escape '%{}'",
                        scrub_graph_err_token(other)
                    ));
                }
            }
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

impl GraphShardV1 {
    /// Encodes the shard into deterministic `SRX-GRAPH-V1` line-oriented storage (`OQ-H4-1`).
    pub fn encode_shard(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{GRAPH_SHARD_MAGIC}");
        let _ = writeln!(out, "schema_ver={}", self.schema_ver);
        let _ = writeln!(out, "root_blake3={}", self.root_blake3);
        let _ = writeln!(out, "node_count={}", self.nodes.len());
        for n in &self.nodes {
            let sp = escape_pipe_field(n.source_path.as_deref().unwrap_or(""));
            let nm = escape_pipe_field(&n.name);
            let ir_hex = hex_encode_bytes(&n.ir_bytes);
            let effs = n.effect_row.join(",");
            let contracts = n.contract_digests.join(",");
            let receipt = n.proof_receipt_blake3.as_deref().unwrap_or("");
            let parents = n.parent_nodes.join(",");
            let _ = writeln!(
                out,
                "node|{}|{}|{nm}|{sp}|{ir_hex}|{effs}|{contracts}|{receipt}|{parents}",
                n.node_blake3,
                n.kind.as_str()
            );
        }
        out
    }

    /// Decodes and validates a `SRX-GRAPH-V1` shard fail-closed.
    pub fn decode_shard(raw: &str) -> Result<Self, String> {
        Self::decode_shard_with_max_nodes(raw, MAX_GRAPH_NODES)
    }

    fn decode_shard_with_max_nodes(raw: &str, max_nodes: usize) -> Result<Self, String> {
        if raw.len() > MAX_GRAPH_SHARD_BYTES {
            return Err(format!(
                "graph shard exceeds {MAX_GRAPH_SHARD_BYTES} byte cap"
            ));
        }
        if has_forbidden_invisible_or_bidi(raw) {
            return Err("graph shard contains forbidden control/BiDi chars".to_owned());
        }
        let mut lines = raw.lines();
        if lines.next() != Some(GRAPH_SHARD_MAGIC) {
            return Err("missing SRX-GRAPH-V1 header".to_owned());
        }
        let mut schema_ver: Option<u32> = None;
        let mut root_blake3: Option<String> = None;
        let mut node_count: Option<usize> = None;
        let mut nodes: Vec<GraphNodeV1> = Vec::new();
        let mut seen_hashes = BTreeSet::new();
        for line in lines {
            if line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix("schema_ver=") {
                if schema_ver.is_some() {
                    return Err("duplicate schema_ver".to_owned());
                }
                if !rest.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("invalid schema_ver".to_owned());
                }
                let v = rest
                    .parse::<u32>()
                    .map_err(|_| "invalid schema_ver".to_owned())?;
                if v != GRAPH_SCHEMA_VERSION {
                    return Err(format!("unsupported schema_ver {v}"));
                }
                schema_ver = Some(v);
            } else if let Some(rest) = line.strip_prefix("root_blake3=") {
                if root_blake3.is_some() {
                    return Err("duplicate root_blake3".to_owned());
                }
                if !is_lower_hex_64(rest) {
                    return Err("invalid root_blake3".to_owned());
                }
                root_blake3 = Some(rest.to_owned());
            } else if let Some(rest) = line.strip_prefix("node_count=") {
                if node_count.is_some() {
                    return Err("duplicate node_count".to_owned());
                }
                if !rest.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("invalid node_count".to_owned());
                }
                let c = rest
                    .parse::<usize>()
                    .map_err(|_| "invalid node_count".to_owned())?;
                if c > max_nodes {
                    return Err(format!("node_count {c} exceeds {max_nodes}"));
                }
                node_count = Some(c);
            } else if let Some(rest) = line.strip_prefix("node|") {
                if nodes.len() >= max_nodes {
                    return Err(format!("node count exceeds {max_nodes}"));
                }
                let parts: Vec<&str> = rest.split('|').collect();
                if parts.len() != 9 {
                    return Err(format!("expected 9 node fields, got {}", parts.len()));
                }
                let hash = parts[0];
                if !is_lower_hex_64(hash) {
                    return Err("invalid node_blake3".to_owned());
                }
                if !seen_hashes.insert(hash.to_owned()) {
                    return Err(format!("duplicate node_blake3 '{hash}'"));
                }
                let kind = GraphNodeKind::parse(parts[1])?;
                let name = unescape_pipe_field(parts[2])?;
                let sp_raw = unescape_pipe_field(parts[3])?;
                let source_path = if sp_raw.is_empty() {
                    None
                } else {
                    Some(normalize_rel_source_path(&sp_raw)?)
                };
                let ir_bytes = hex_decode_bytes(parts[4])?;
                let split_csv = |s: &str| -> Vec<String> {
                    if s.is_empty() {
                        Vec::new()
                    } else {
                        s.split(',').map(str::to_owned).collect()
                    }
                };
                let effect_row = split_csv(parts[5]);
                let contract_digests = split_csv(parts[6]);
                let proof_receipt_blake3 = if parts[7].is_empty() {
                    None
                } else if is_lower_hex_64(parts[7]) {
                    Some(parts[7].to_owned())
                } else {
                    return Err("invalid proof_receipt_blake3".to_owned());
                };
                let parent_nodes = split_csv(parts[8]);
                let expected = compute_node_digest(
                    kind,
                    &name,
                    source_path.as_deref(),
                    &ir_bytes,
                    &effect_row,
                    &contract_digests,
                    proof_receipt_blake3.as_deref(),
                    &parent_nodes,
                );
                if expected != hash {
                    return Err(format!(
                        "node digest mismatch for '{}'",
                        scrub_graph_err_token(&name)
                    ));
                }
                nodes.push(GraphNodeV1 {
                    node_blake3: hash.to_owned(),
                    kind,
                    name,
                    source_path,
                    ir_bytes,
                    effect_row,
                    contract_digests,
                    proof_receipt_blake3,
                    parent_nodes,
                });
            } else {
                return Err(format!(
                    "unknown graph shard directive '{}'",
                    scrub_graph_err_token(line)
                ));
            }
        }
        let schema_ver = schema_ver.ok_or_else(|| "missing schema_ver".to_owned())?;
        let root_blake3 = root_blake3.ok_or_else(|| "missing root_blake3".to_owned())?;
        let expected_count = node_count.ok_or_else(|| "missing node_count".to_owned())?;
        if nodes.len() != expected_count {
            return Err(format!(
                "node_count mismatch: header {expected_count}, parsed {}",
                nodes.len()
            ));
        }
        let mut sorted = nodes;
        sorted.sort_by(|a, b| a.node_blake3.cmp(&b.node_blake3));
        let computed_root = compute_root_digest(&sorted);
        if computed_root != root_blake3 {
            return Err(format!(
                "shard root mismatch: header {root_blake3}, computed {computed_root}"
            ));
        }
        Ok(Self {
            schema_ver,
            root_blake3,
            nodes: sorted,
        })
    }
}

fn ensure_safe_depot_dir(depot_dir: &Path) -> Result<(), String> {
    crate::depot::check_safe_ancestors_nofollow(depot_dir)?;
    match fs::symlink_metadata(depot_dir) {
        Ok(meta) => {
            if crate::backend_common::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                return Err(format!(
                    "refusing symlink or non-directory depot '{}'",
                    depot_dir.display()
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(depot_dir)
                .map_err(|err| format!("failed creating depot '{}': {err}", depot_dir.display()))?;
            let post = fs::symlink_metadata(depot_dir)
                .map_err(|err| format!("failed stating depot '{}': {err}", depot_dir.display()))?;
            if crate::backend_common::is_symlink_or_reparse(&post) || !post.file_type().is_dir() {
                return Err(format!(
                    "refusing symlink or non-directory depot '{}'",
                    depot_dir.display()
                ));
            }
        }
        Err(e) => {
            return Err(format!(
                "failed inspecting depot '{}': {e}",
                depot_dir.display()
            ));
        }
    }
    Ok(())
}

/// Atomically writes `shard` to `<depot_dir>/graph-v1.shard` with `O_NOFOLLOW` and mode `0600`.
pub fn write_graph_shard(depot_dir: &Path, shard: &GraphShardV1) -> Result<PathBuf, String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    ensure_safe_depot_dir(depot_dir)?;
    let target = depot_dir.join(GRAPH_SHARD_FILENAME);
    if let Ok(meta) = fs::symlink_metadata(&target)
        && (crate::backend_common::is_symlink_or_reparse(&meta) || !meta.file_type().is_file())
    {
        return Err(format!(
            "refusing symlink or non-regular shard '{}'",
            target.display()
        ));
    }
    let encoded = shard.encode_shard();
    if encoded.len() > MAX_GRAPH_SHARD_BYTES {
        return Err("encoded graph shard exceeds 16 MiB cap".to_owned());
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = depot_dir.join(format!(
        ".{GRAPH_SHARD_FILENAME}.tmp.{}.{seq}",
        std::process::id()
    ));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600)
            .custom_flags(crate::unix_open_custom_flags());
    }
    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("failed creating temp shard: {e}"))?;
    if let Err(e) = file
        .write_all(encoded.as_bytes())
        .and_then(|()| file.sync_all())
    {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed writing temp shard: {e}"));
    }
    drop(file);
    fs::rename(&tmp, &target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("failed committing graph shard: {e}")
    })?;
    Ok(target)
}

/// Reads and validates `<depot_dir>/graph-v1.shard` with `O_NOFOLLOW` and size bounds.
pub fn read_graph_shard(depot_dir: &Path) -> Result<GraphShardV1, String> {
    let target = depot_dir.join(GRAPH_SHARD_FILENAME);
    crate::depot::check_safe_ancestors_nofollow(&target)?;
    let meta = fs::symlink_metadata(&target)
        .map_err(|e| format!("failed stating '{}': {e}", target.display()))?;
    if crate::backend_common::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
        return Err(format!(
            "refusing symlink or non-regular shard '{}'",
            target.display()
        ));
    }
    if meta.len() > MAX_GRAPH_SHARD_BYTES as u64 {
        return Err("graph shard exceeds 16 MiB cap".to_owned());
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(crate::unix_open_custom_flags());
    }
    let file = opts
        .open(&target)
        .map_err(|e| format!("failed opening graph shard: {e}"))?;
    let fmeta = file
        .metadata()
        .map_err(|e| format!("failed stating opened graph shard: {e}"))?;
    if crate::backend_common::is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        return Err(format!(
            "refusing symlink or non-regular opened shard '{}'",
            target.display()
        ));
    }
    if fmeta.len() > MAX_GRAPH_SHARD_BYTES as u64 {
        return Err("graph shard exceeds 16 MiB cap".to_owned());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if (meta.dev(), meta.ino()) != (fmeta.dev(), fmeta.ino()) {
            return Err(format!(
                "graph shard '{}' changed while opening",
                target.display()
            ));
        }
    }
    let mut buf = Vec::new();
    file.take((MAX_GRAPH_SHARD_BYTES as u64).saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed reading graph shard: {e}"))?;
    if buf.len() > MAX_GRAPH_SHARD_BYTES {
        return Err("graph shard exceeded 16 MiB cap while reading".to_owned());
    }
    let raw = String::from_utf8(buf).map_err(|e| format!("graph shard not UTF-8: {e}"))?;
    GraphShardV1::decode_shard(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_trojan_source_bidi_and_tag_chars() {
        assert!(!has_forbidden_invisible_or_bidi(
            "pub fn ok() -> U64 ! {} { 0 }\n"
        ));
        assert!(has_forbidden_invisible_or_bidi("pub fn bad\u{202E}() {}"));
        assert!(has_forbidden_invisible_or_bidi("pub fn bad\u{E0001}() {}"));
        assert!(has_forbidden_invisible_or_bidi("pub fn bad\0() {}"));
    }

    #[test]
    fn shard_encode_decode_roundtrips_and_detects_tamper() -> Result<(), String> {
        let src = "pub fn add(a: U64, b: U64) -> U64 ! {} { a + b }\n";
        let shard = index_source_to_graph("src/math.sn", src)?;
        let encoded = shard.encode_shard();
        let decoded = GraphShardV1::decode_shard(&encoded)?;
        assert_eq!(decoded, shard);

        let tampered = encoded.replace("add", "sub");
        assert!(GraphShardV1::decode_shard(&tampered).is_err());
        Ok(())
    }

    #[test]
    fn hardens_invisibles_reserved_paths_signed_counts_and_error_scrubbing() {
        for ch in [
            '\u{0085}', '\u{3164}', '\u{FE0F}', '\u{FEFF}', '\u{000B}', '\u{000C}',
        ] {
            let s = format!("pub fn bad{ch}() {{}}");
            assert!(
                has_forbidden_invisible_or_bidi(&s),
                "expected rejection for U+{:04X}",
                ch as u32
            );
        }

        let src = "pub fn ok() -> U64 ! {} { 0 }\n";
        for bad_path in [
            "src/CON.sn",
            "src/NUL",
            "src/LPT0.sn",
            "src/CONIN$",
            "src/foo.",
        ] {
            assert!(
                index_source_to_graph(bad_path, src).is_err(),
                "expected rejection for {bad_path:?}"
            );
        }

        let bad_schema = format!("{GRAPH_SHARD_MAGIC}\nschema_ver=+1\n");
        assert!(GraphShardV1::decode_shard(&bad_schema).is_err());
        let bad_count = format!("{GRAPH_SHARD_MAGIC}\nschema_ver=1\nnode_count=+1\n");
        assert!(GraphShardV1::decode_shard(&bad_count).is_err());

        let mut excess = format!(
            "{GRAPH_SHARD_MAGIC}\nschema_ver=1\nroot_blake3={}\nnode_count=0\n",
            "0".repeat(64)
        );
        #[cfg(miri)]
        let node_limit = 8usize;
        #[cfg(not(miri))]
        let node_limit = MAX_GRAPH_NODES;
        for i in 0..node_limit {
            let n = build_node(
                GraphNodeKind::Fn,
                format!("f{i}"),
                None,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                None,
                Vec::new(),
            );
            let _ = writeln!(excess, "node|{}|Fn|{}||||||", n.node_blake3, n.name);
        }
        excess.push_str("node|x\n");
        #[cfg(miri)]
        let excess_res = GraphShardV1::decode_shard_with_max_nodes(&excess, node_limit);
        #[cfg(not(miri))]
        let excess_res = GraphShardV1::decode_shard(&excess);
        let excess_err = excess_res.err().unwrap_or_default();
        assert!(
            excess_err.contains("node count exceeds"),
            "unexpected excess error: {excess_err}"
        );

        let kind_err = GraphNodeKind::parse("\x1b[31m\u{202E}sk_live_kind_canary")
            .err()
            .unwrap_or_default();
        assert!(kind_err.contains("[REDACTED:K-INV-12]"), "{kind_err}");
        assert!(!kind_err.contains("kind_canary"), "{kind_err}");
        assert!(!kind_err.contains('\x1b') && !kind_err.contains('\u{202E}'));

        let fmt_err = GraphExportFormat::parse("\x1b[31m\u{202E}SRX-PQC-SK1:fmt_canary")
            .err()
            .unwrap_or_default();
        assert!(fmt_err.contains("[REDACTED:K-INV-12]"), "{fmt_err}");
        assert!(!fmt_err.contains("fmt_canary"), "{fmt_err}");
        assert!(!fmt_err.contains('\x1b') && !fmt_err.contains('\u{202E}'));

        let dir_err =
            GraphShardV1::decode_shard(&format!("{GRAPH_SHARD_MAGIC}\nsk_live_directive_canary\n"))
                .err()
                .unwrap_or_default();
        assert!(dir_err.contains("[REDACTED:K-INV-12]"), "{dir_err}");
        assert!(!dir_err.contains("directive_canary"), "{dir_err}");
    }
}
