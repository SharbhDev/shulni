use crate::compiler::{JsonVal, parse_json, sanitize_error_text};
use crate::error::SiteError;
use crate::http::{
    HttpRequest, HttpsClient, MAX_ERROR_BODY_CHARS, Method, MultipartPart, encode_multipart_form,
    validate_url_path_segment,
};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const CF_API_BASE: &str = "https://api.cloudflare.com/client/v4";
const USER_AGENT: &str = concat!("sn-site/", env!("CARGO_PKG_VERSION"));
const MAX_FILES: usize = 20_000;
const MAX_BUNDLE_DEPTH: usize = 32;
const MAX_BUNDLE_SCAN_ENTRIES: usize = 32_768;
const MAX_ASSET_BYTES: u64 = 25 * 1024 * 1024;
const MAX_BATCH_BYTES: usize = 12 * 1024 * 1024;
const MAX_BATCH_ITEMS: usize = 500;

const BLAKE3_IV: [u32; 8] = [
    0x6A09_E667,
    0xBB67_AE85,
    0x3C6E_F372,
    0xA54F_F53A,
    0x510E_527F,
    0x9B05_688C,
    0x1F83_D9AB,
    0x5BE0_CD19,
];

const MSG_PERMUTATION: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];

const BLOCK_LEN: usize = 64;
const CHUNK_LEN: usize = 1024;
const CHUNK_START: u32 = 1;
const CHUNK_END: u32 = 2;
const PARENT: u32 = 4;
const ROOT: u32 = 8;

#[derive(Debug, Clone)]
pub struct DeployOptions {
    pub dir: PathBuf,
    pub project: String,
    pub branch: String,
    pub account_id: Option<String>,
    pub commit_hash: Option<String>,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub struct DeployReport {
    pub project: String,
    pub branch: String,
    pub dry_run: bool,
    pub total_files: usize,
    pub unique_assets: usize,
    pub uploaded_assets: usize,
    pub batch_count: usize,
    pub has_headers: bool,
    pub has_redirects: bool,
    pub deployment_id: Option<String>,
    pub deployment_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AssetPayload {
    pub key: String,
    pub content_type: &'static str,
    pub value_base64: String,
    pub json_len: usize,
}

#[derive(Debug, Clone)]
pub struct DeployBundle {
    pub manifest: BTreeMap<String, String>,
    pub assets: BTreeMap<String, AssetPayload>,
    pub headers_path: Option<PathBuf>,
    pub redirects_path: Option<PathBuf>,
}

#[derive(Clone, Copy)]
struct Output {
    input_cv: [u32; 8],
    block_words: [u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
}

impl Output {
    fn chaining_value(self) -> [u32; 8] {
        let out = compress(
            &self.input_cv,
            &self.block_words,
            self.counter,
            self.block_len,
            self.flags,
        );
        [
            out[0], out[1], out[2], out[3], out[4], out[5], out[6], out[7],
        ]
    }

    fn root_hash_bytes(self) -> [u8; 32] {
        let out = compress(
            &self.input_cv,
            &self.block_words,
            0,
            self.block_len,
            self.flags | ROOT,
        );
        let mut bytes = [0u8; 32];
        for (i, word) in out[..8].iter().enumerate() {
            bytes[i * 4..(i + 1) * 4].copy_from_slice(&word.to_le_bytes());
        }
        bytes
    }
}

#[inline]
fn g(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, mx: u32, my: u32) {
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(mx);
    state[d] = (state[d] ^ state[a]).rotate_right(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(12);
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(my);
    state[d] = (state[d] ^ state[a]).rotate_right(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(7);
}

fn round_fn(state: &mut [u32; 16], m: &[u32; 16]) {
    // Columns
    g(state, 0, 4, 8, 12, m[0], m[1]);
    g(state, 1, 5, 9, 13, m[2], m[3]);
    g(state, 2, 6, 10, 14, m[4], m[5]);
    g(state, 3, 7, 11, 15, m[6], m[7]);
    // Diagonals
    g(state, 0, 5, 10, 15, m[8], m[9]);
    g(state, 1, 6, 11, 12, m[10], m[11]);
    g(state, 2, 7, 8, 13, m[12], m[13]);
    g(state, 3, 4, 9, 14, m[14], m[15]);
}

fn permute(m: &mut [u32; 16]) {
    let mut next = [0u32; 16];
    for (i, &src) in MSG_PERMUTATION.iter().enumerate() {
        next[i] = m[src];
    }
    *m = next;
}

fn compress(
    cv: &[u32; 8],
    block_words: &[u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
) -> [u32; 16] {
    let mut state = [
        cv[0],
        cv[1],
        cv[2],
        cv[3],
        cv[4],
        cv[5],
        cv[6],
        cv[7],
        BLAKE3_IV[0],
        BLAKE3_IV[1],
        BLAKE3_IV[2],
        BLAKE3_IV[3],
        counter as u32,
        (counter >> 32) as u32,
        block_len,
        flags,
    ];
    let mut m = *block_words;
    for r in 0..7 {
        round_fn(&mut state, &m);
        if r < 6 {
            permute(&mut m);
        }
    }
    for i in 0..8 {
        state[i] ^= state[i + 8];
        state[i + 8] ^= cv[i];
    }
    state
}

fn words_from_block(block: &[u8]) -> [u32; 16] {
    let mut words = [0u32; 16];
    for (i, word) in words.iter_mut().enumerate() {
        let start = i * 4;
        if start < block.len() {
            let mut buf = [0u8; 4];
            let copy_len = (block.len() - start).min(4);
            buf[..copy_len].copy_from_slice(&block[start..start + copy_len]);
            *word = u32::from_le_bytes(buf);
        }
    }
    words
}

fn parent_output(left_cv: [u32; 8], right_cv: [u32; 8]) -> Output {
    let mut block_words = [0u32; 16];
    block_words[..8].copy_from_slice(&left_cv);
    block_words[8..].copy_from_slice(&right_cv);
    Output {
        input_cv: BLAKE3_IV,
        block_words,
        counter: 0,
        block_len: BLOCK_LEN as u32,
        flags: PARENT,
    }
}

fn chunk_output(chunk: &[u8], chunk_counter: u64) -> Output {
    let mut cv = BLAKE3_IV;
    let mut blocks_compressed: u32 = 0;
    let mut offset = 0usize;

    while chunk.len().saturating_sub(offset) > BLOCK_LEN {
        let start_flag = if blocks_compressed == 0 {
            CHUNK_START
        } else {
            0
        };
        let words = words_from_block(&chunk[offset..offset + BLOCK_LEN]);
        let compressed = compress(&cv, &words, chunk_counter, BLOCK_LEN as u32, start_flag);
        cv = [
            compressed[0],
            compressed[1],
            compressed[2],
            compressed[3],
            compressed[4],
            compressed[5],
            compressed[6],
            compressed[7],
        ];
        blocks_compressed += 1;
        offset += BLOCK_LEN;
    }

    let start_flag = if blocks_compressed == 0 {
        CHUNK_START
    } else {
        0
    };
    let tail = &chunk[offset..];
    Output {
        input_cv: cv,
        block_words: words_from_block(tail),
        counter: chunk_counter,
        block_len: tail.len() as u32,
        flags: start_flag | CHUNK_END,
    }
}

pub fn blake3_hash(input: &[u8]) -> [u8; 32] {
    if input.len() <= CHUNK_LEN {
        return chunk_output(input, 0).root_hash_bytes();
    }

    let mut cv_stack: Vec<[u32; 8]> = Vec::new();
    let mut offset = 0usize;
    let mut chunk_counter: u64 = 0;

    while input.len() - offset > CHUNK_LEN {
        let mut new_cv =
            chunk_output(&input[offset..offset + CHUNK_LEN], chunk_counter).chaining_value();
        chunk_counter += 1;
        offset += CHUNK_LEN;

        let mut total_chunks = chunk_counter;
        while total_chunks & 1 == 0 {
            if let Some(left) = cv_stack.pop() {
                new_cv = parent_output(left, new_cv).chaining_value();
            }
            total_chunks >>= 1;
        }
        cv_stack.push(new_cv);
    }

    let mut output = chunk_output(&input[offset..], chunk_counter);
    while let Some(left) = cv_stack.pop() {
        output = parent_output(left, output.chaining_value());
    }
    output.root_hash_bytes()
}

pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, rem) = input.as_chunks::<3>();
    for &[a, b, c] in chunks {
        let n = ((a as u32) << 16) | ((b as u32) << 8) | (c as u32);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
    match rem {
        [a] => {
            let n = (*a as u32) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = ((*a as u32) << 16) | ((*b as u32) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

pub fn hash_pages_asset(bytes: &[u8], rel_path: &str) -> (String, String) {
    let b64 = base64_encode(bytes);
    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let mut material = Vec::with_capacity(b64.len() + ext.len());
    material.extend_from_slice(b64.as_bytes());
    material.extend_from_slice(ext.as_bytes());
    let digest = blake3_hash(&material);
    let mut hex = String::with_capacity(32);
    for byte in &digest[..16] {
        hex.push_str(&format!("{byte:02x}"));
    }
    (hex, b64)
}

pub fn content_type_for_path(rel_path: &str) -> &'static str {
    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "txt" => "text/plain; charset=utf-8",
        "yaml" | "yml" => "text/yaml; charset=utf-8",
        "lark" | "sn" | "md" | "toml" | "bib" => "text/plain; charset=utf-8",
        "jsonl" => "application/x-ndjson; charset=utf-8",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => "application/octet-stream",
    }
}

fn walk_bundle_files(
    root: &Path,
    dir: &Path,
    depth: usize,
    visited: &mut usize,
    files: &mut Vec<(String, PathBuf)>,
) -> Result<(), SiteError> {
    if depth > MAX_BUNDLE_DEPTH {
        return Err(SiteError::BudgetExceeded(format!(
            "Deploy bundle directory depth exceeded {MAX_BUNDLE_DEPTH} at '{}'.",
            dir.display()
        )));
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        if *visited >= MAX_BUNDLE_SCAN_ENTRIES {
            return Err(SiteError::BudgetExceeded(format!(
                "Deploy bundle scan exceeded {MAX_BUNDLE_SCAN_ENTRIES} entries at '{}'.",
                dir.display()
            )));
        }
        *visited += 1;
        entries.push(entry?);
    }
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if crate::is_symlink_or_reparse(&meta) {
            return Err(SiteError::SecurityViolation(format!(
                "Deploy bundle entry '{}' must not be a symlink.",
                path.display()
            )));
        }
        if meta.file_type().is_dir() {
            walk_bundle_files(root, &path, depth + 1, visited, files)?;
        } else if meta.file_type().is_file() {
            let rel_path = path
                .strip_prefix(root)
                .map_err(|_| SiteError::DeployFailure("Failed to strip bundle root.".to_owned()))?;
            let rel_str = rel_path.to_str().ok_or_else(|| {
                SiteError::DeployFailure(format!(
                    "Deploy bundle path '{}' is not valid UTF-8.",
                    path.display()
                ))
            })?;
            let rel = rel_str.replace('\\', "/");
            if crate::has_control_or_invisible(&rel) {
                return Err(SiteError::SecurityViolation(
                    "Deploy bundle path contains disallowed control or invisible characters."
                        .to_owned(),
                ));
            }
            files.push((rel, path));
        } else {
            return Err(SiteError::SecurityViolation(format!(
                "Deploy bundle entry '{}' must be a regular file or directory.",
                crate::cli::sanitize_terminal_text(&path.display().to_string())
            )));
        }
    }
    Ok(())
}

pub fn collect_deploy_bundle(dir: &Path) -> Result<DeployBundle, SiteError> {
    crate::reject_symlink_ancestors(dir)?;
    let dir_meta = fs::symlink_metadata(dir).map_err(|_| {
        SiteError::InvalidManifest(format!(
            "Deploy directory '{}' does not exist.",
            dir.display()
        ))
    })?;
    if crate::is_symlink_or_reparse(&dir_meta) || !dir_meta.file_type().is_dir() {
        return Err(SiteError::SecurityViolation(format!(
            "Deploy directory '{}' must be a regular non-symlink directory.",
            dir.display()
        )));
    }
    let mut files = Vec::new();
    let mut visited = 0usize;
    walk_bundle_files(dir, dir, 0, &mut visited, &mut files)?;

    let mut manifest = BTreeMap::new();
    let mut assets = BTreeMap::new();
    let mut headers_path = None;
    let mut redirects_path = None;

    for (rel, path) in files {
        if rel == "_headers" {
            headers_path = Some(path);
            continue;
        }
        if rel == "_redirects" {
            redirects_path = Some(path);
            continue;
        }
        let bytes = crate::read_regular_capped(&path, MAX_ASSET_BYTES)?;
        let (key, value_base64) = hash_pages_asset(&bytes, &rel);
        let content_type = content_type_for_path(&rel);
        let manifest_key = format!("/{rel}");
        manifest.insert(manifest_key, key.clone());
        assets.entry(key.clone()).or_insert_with(|| {
            let json_len = key.len() + value_base64.len() + content_type.len() + 80;
            AssetPayload {
                key,
                content_type,
                value_base64,
                json_len,
            }
        });
    }

    if manifest.is_empty() {
        return Err(SiteError::DeployFailure(
            "Deploy bundle contains zero static files.".to_owned(),
        ));
    }
    if manifest.len() > MAX_FILES {
        return Err(SiteError::DeployFailure(format!(
            "Deploy bundle has {} files, exceeding Cloudflare Pages limit of {MAX_FILES}.",
            manifest.len()
        )));
    }

    Ok(DeployBundle {
        manifest,
        assets,
        headers_path,
        redirects_path,
    })
}

fn plan_upload_batches<'a>(
    assets: &'a BTreeMap<String, AssetPayload>,
    missing: &BTreeSet<String>,
) -> Vec<Vec<&'a AssetPayload>> {
    let mut batches: Vec<Vec<&'a AssetPayload>> = Vec::new();
    let mut current: Vec<&'a AssetPayload> = Vec::new();
    let mut current_bytes = 2usize;

    for (key, payload) in assets {
        if !missing.contains(key) {
            continue;
        }
        if !current.is_empty()
            && (current.len() >= MAX_BATCH_ITEMS
                || current_bytes + payload.json_len + 1 > MAX_BATCH_BYTES)
        {
            batches.push(current);
            current = Vec::new();
            current_bytes = 2;
        }
        current_bytes += payload.json_len + 1;
        current.push(payload);
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

fn json_escape_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{007F}' || ('\u{0080}'..='\u{009F}').contains(&c) => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if crate::is_bidi_or_invisible(c) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out
}

fn encode_hashes_json(hashes: impl IntoIterator<Item = String>) -> String {
    let mut out = String::from("{\"hashes\":[");
    for (i, h) in hashes.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        out.push_str(&json_escape_string(&h));
        out.push('"');
    }
    out.push_str("]}");
    out
}

fn encode_manifest_json(manifest: &BTreeMap<String, String>) -> String {
    let mut out = String::from("{");
    for (i, (k, v)) in manifest.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        out.push_str(&json_escape_string(k));
        out.push_str("\":\"");
        out.push_str(&json_escape_string(v));
        out.push('"');
    }
    out.push('}');
    out
}

fn encode_upload_batch_json(batch: &[&AssetPayload]) -> String {
    let mut out = String::from("[");
    for (i, item) in batch.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"key\":\"");
        out.push_str(&json_escape_string(&item.key));
        out.push_str("\",\"value\":\"");
        out.push_str(&item.value_base64);
        out.push_str("\",\"metadata\":{\"contentType\":\"");
        out.push_str(item.content_type);
        out.push_str("\"},\"base64\":true}");
    }
    out.push(']');
    out
}

fn parse_cf_envelope(
    body: &str,
    context: &str,
    secret: &str,
) -> Result<BTreeMap<String, JsonVal>, SiteError> {
    let format_err = |raw: &str| {
        let redacted = crate::http::redact_secret(raw, secret);
        sanitize_error_text(&redacted, MAX_ERROR_BODY_CHARS)
    };
    let parsed = parse_json(body).map_err(|e| {
        SiteError::DeployFailure(format!(
            "{context} returned invalid JSON ({e}): {}",
            format_err(body)
        ))
    })?;
    let JsonVal::Object(obj) = parsed else {
        return Err(SiteError::DeployFailure(format!(
            "{context} returned non-object JSON response: {}",
            format_err(body)
        )));
    };
    if obj.get("success") == Some(&JsonVal::Bool(true)) {
        Ok(obj)
    } else {
        Err(SiteError::DeployFailure(format!(
            "{context} returned error response: {}",
            format_err(body)
        )))
    }
}

fn cf_result_str(obj: &BTreeMap<String, JsonVal>, field: &str) -> Option<String> {
    let Some(JsonVal::Object(res)) = obj.get("result") else {
        return None;
    };
    match res.get(field) {
        Some(JsonVal::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

fn cf_result_str_array(obj: &BTreeMap<String, JsonVal>) -> Result<Vec<String>, SiteError> {
    let Some(JsonVal::Array(items)) = obj.get("result") else {
        return Err(SiteError::DeployFailure(
            "Cloudflare response missing 'result' array.".to_owned(),
        ));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            JsonVal::Str(s) => out.push(s.clone()),
            _ => {
                return Err(SiteError::DeployFailure(
                    "Unexpected non-string entry in 'result' array.".to_owned(),
                ));
            }
        }
    }
    Ok(out)
}

fn validate_secret_token(token: &str, label: &str) -> Result<(), SiteError> {
    crate::http::validate_secret_token(token, label).map_err(SiteError::DeployFailure)
}

trait PagesTransport {
    fn send(&self, req: &HttpRequest<'_>, context: &str) -> Result<String, SiteError>;
}

impl PagesTransport for HttpsClient {
    fn send(&self, req: &HttpRequest<'_>, context: &str) -> Result<String, SiteError> {
        self.send_https(req, context)
            .map_err(SiteError::DeployFailure)
    }
}

fn validate_deploy_metadata(opts: &DeployOptions) -> Result<(), SiteError> {
    if opts.project.trim().is_empty() {
        return Err(SiteError::CliUsage(
            "deploy requires non-empty '--project <name>'.".to_owned(),
        ));
    }
    validate_url_path_segment(&opts.project, "--project").map_err(SiteError::CliUsage)?;
    if opts.branch.trim().is_empty()
        || opts.branch.len() > crate::cli::MAX_CLI_ARG_BYTES
        || opts.branch.chars().any(char::is_whitespace)
        || crate::has_control_or_invisible(&opts.branch)
    {
        return Err(SiteError::CliUsage(
            "deploy requires non-empty '--branch <name>' without whitespace, control, or invisible characters."
                .to_owned(),
        ));
    }
    if let Some(sha) = &opts.commit_hash
        && !sha.trim().is_empty()
        && (sha.len() > crate::cli::MAX_CLI_ARG_BYTES
            || sha.trim().chars().any(char::is_whitespace)
            || crate::has_control_or_invisible(sha))
    {
        return Err(SiteError::CliUsage(
            "deploy '--commit-hash' must not exceed max length or contain whitespace, control, or invisible characters."
                .to_owned(),
        ));
    }
    Ok(())
}

fn deploy_pages_with_transport(
    opts: &DeployOptions,
    bundle: &DeployBundle,
    api_base: &str,
    api_token: &str,
    account_id: &str,
    transport: &dyn PagesTransport,
) -> Result<DeployReport, SiteError> {
    validate_secret_token(api_token, "CLOUDFLARE_API_TOKEN")?;
    validate_url_path_segment(account_id, "CLOUDFLARE_ACCOUNT_ID")
        .map_err(SiteError::DeployFailure)?;
    validate_deploy_metadata(opts)?;

    let total_files = bundle.manifest.len();
    let unique_assets = bundle.assets.len();
    let all_hashes: BTreeSet<String> = bundle.assets.keys().cloned().collect();

    // Step 1: Acquire short-lived Pages upload JWT.
    let token_url = format!(
        "{api_base}/accounts/{account_id}/pages/projects/{}/upload-token",
        opts.project
    );
    let token_body = transport.send(
        &HttpRequest {
            method: Method::Get,
            url: &token_url,
            bearer_token: api_token,
            content_type: None,
            body: b"",
            user_agent: USER_AGENT,
        },
        "GET upload-token",
    )?;
    let token_obj = parse_cf_envelope(&token_body, "GET upload-token", api_token)?;
    let upload_jwt = cf_result_str(&token_obj, "jwt").ok_or_else(|| {
        SiteError::DeployFailure("GET upload-token response missing 'jwt' field.".to_owned())
    })?;
    validate_secret_token(&upload_jwt, "upload JWT")?;

    // Step 2: Check which asset hashes are missing on Cloudflare's edge.
    let check_payload = encode_hashes_json(all_hashes.iter().cloned());
    let check_url = format!("{api_base}/pages/assets/check-missing");
    let check_body = transport.send(
        &HttpRequest {
            method: Method::Post,
            url: &check_url,
            bearer_token: &upload_jwt,
            content_type: Some("application/json"),
            body: check_payload.as_bytes(),
            user_agent: USER_AGENT,
        },
        "POST check-missing",
    )?;
    let check_obj = parse_cf_envelope(&check_body, "POST check-missing", &upload_jwt)?;
    let missing_vec = cf_result_str_array(&check_obj)?;
    let missing: BTreeSet<String> = missing_vec.into_iter().collect();

    // Step 3: Upload missing assets in bounded JSON batches.
    let batches = plan_upload_batches(&bundle.assets, &missing);
    let mut uploaded_assets = 0usize;
    let upload_url = format!("{api_base}/pages/assets/upload");
    for batch in &batches {
        let batch_json = encode_upload_batch_json(batch);
        let upload_body = transport.send(
            &HttpRequest {
                method: Method::Post,
                url: &upload_url,
                bearer_token: &upload_jwt,
                content_type: Some("application/json"),
                body: batch_json.as_bytes(),
                user_agent: USER_AGENT,
            },
            "POST assets/upload",
        )?;
        let _ = parse_cf_envelope(&upload_body, "POST assets/upload", &upload_jwt)?;
        uploaded_assets += batch.len();
    }

    // Step 4: Register all hashes in the project asset ledger.
    let upsert_url = format!("{api_base}/pages/assets/upsert-hashes");
    let upsert_body = transport.send(
        &HttpRequest {
            method: Method::Post,
            url: &upsert_url,
            bearer_token: &upload_jwt,
            content_type: Some("application/json"),
            body: check_payload.as_bytes(),
            user_agent: USER_AGENT,
        },
        "POST upsert-hashes",
    )?;
    let _ = parse_cf_envelope(&upsert_body, "POST upsert-hashes", &upload_jwt)?;

    // Step 5: Create the Pages deployment with manifest and edge config files.
    let manifest_json = encode_manifest_json(&bundle.manifest);
    let headers_bytes = match &bundle.headers_path {
        Some(path) => Some(crate::read_regular_capped(path, MAX_ASSET_BYTES)?),
        None => None,
    };
    let redirects_bytes = match &bundle.redirects_path {
        Some(path) => Some(crate::read_regular_capped(path, MAX_ASSET_BYTES)?),
        None => None,
    };

    let mut parts = vec![
        MultipartPart {
            name: "manifest",
            filename: None,
            content_type: Some("application/json"),
            data: manifest_json.as_bytes(),
        },
        MultipartPart {
            name: "branch",
            filename: None,
            content_type: None,
            data: opts.branch.as_bytes(),
        },
        MultipartPart {
            name: "commit_dirty",
            filename: None,
            content_type: None,
            data: b"false",
        },
    ];
    if let Some(sha) = &opts.commit_hash
        && !sha.trim().is_empty()
    {
        parts.push(MultipartPart {
            name: "commit_hash",
            filename: None,
            content_type: None,
            data: sha.trim().as_bytes(),
        });
    }
    if let Some(bytes) = &headers_bytes {
        parts.push(MultipartPart {
            name: "_headers",
            filename: Some("_headers"),
            content_type: Some("text/plain"),
            data: bytes,
        });
    }
    if let Some(bytes) = &redirects_bytes {
        parts.push(MultipartPart {
            name: "_redirects",
            filename: Some("_redirects"),
            content_type: Some("text/plain"),
            data: bytes,
        });
    }

    let (multipart_ct, multipart_body) =
        encode_multipart_form(&parts).map_err(SiteError::DeployFailure)?;
    let deploy_url = format!(
        "{api_base}/accounts/{account_id}/pages/projects/{}/deployments",
        opts.project
    );
    let deploy_body = transport.send(
        &HttpRequest {
            method: Method::Post,
            url: &deploy_url,
            bearer_token: api_token,
            content_type: Some(&multipart_ct),
            body: &multipart_body,
            user_agent: USER_AGENT,
        },
        "POST deployments",
    )?;
    let deploy_obj = parse_cf_envelope(&deploy_body, "POST deployments", api_token)?;

    Ok(DeployReport {
        project: opts.project.clone(),
        branch: opts.branch.clone(),
        dry_run: false,
        total_files,
        unique_assets,
        uploaded_assets,
        batch_count: batches.len(),
        has_headers: bundle.headers_path.is_some(),
        has_redirects: bundle.redirects_path.is_some(),
        deployment_id: cf_result_str(&deploy_obj, "id").map(|s| sanitize_error_text(&s, 256)),
        deployment_url: cf_result_str(&deploy_obj, "url").map(|s| sanitize_error_text(&s, 512)),
    })
}

pub fn deploy_pages(opts: &DeployOptions) -> Result<DeployReport, SiteError> {
    validate_deploy_metadata(opts)?;

    let bundle = collect_deploy_bundle(&opts.dir)?;
    let total_files = bundle.manifest.len();
    let unique_assets = bundle.assets.len();
    let all_hashes: BTreeSet<String> = bundle.assets.keys().cloned().collect();

    if opts.dry_run {
        let batches = plan_upload_batches(&bundle.assets, &all_hashes);
        return Ok(DeployReport {
            project: opts.project.clone(),
            branch: opts.branch.clone(),
            dry_run: true,
            total_files,
            unique_assets,
            uploaded_assets: 0,
            batch_count: batches.len(),
            has_headers: bundle.headers_path.is_some(),
            has_redirects: bundle.redirects_path.is_some(),
            deployment_id: None,
            deployment_url: None,
        });
    }

    let api_token = env::var("CLOUDFLARE_API_TOKEN").map_err(|_| {
        SiteError::DeployFailure("CLOUDFLARE_API_TOKEN environment variable is not set.".to_owned())
    })?;
    validate_secret_token(&api_token, "CLOUDFLARE_API_TOKEN")?;

    let account_id = match &opts.account_id {
        Some(id) if !id.trim().is_empty() => id.trim().to_owned(),
        _ => env::var("CLOUDFLARE_ACCOUNT_ID").map_err(|_| {
            SiteError::DeployFailure(
                "CLOUDFLARE_ACCOUNT_ID environment variable is not set.".to_owned(),
            )
        })?,
    };
    if account_id.trim().is_empty() {
        return Err(SiteError::DeployFailure(
            "CLOUDFLARE_ACCOUNT_ID is empty.".to_owned(),
        ));
    }

    let client = HttpsClient::new().map_err(SiteError::DeployFailure)?;
    deploy_pages_with_transport(
        opts,
        &bundle,
        CF_API_BASE,
        &api_token,
        account_id.trim(),
        &client,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{parse_https_url, send_http1_over_stream};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    static TEST_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct LocalTcpTransport;

    impl PagesTransport for LocalTcpTransport {
        fn send(&self, req: &HttpRequest<'_>, context: &str) -> Result<String, SiteError> {
            let parsed = parse_https_url(req.url).map_err(SiteError::DeployFailure)?;
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = TcpStream::connect((parsed.host.as_str(), parsed.port))
                .map_err(|e| SiteError::DeployFailure(format!("{context}: {e}")))?;
            let resp = send_http1_over_stream(&mut stream, &parsed, req, deadline)
                .map_err(SiteError::DeployFailure)?;
            if !(200..=299).contains(&resp.status) {
                let raw = String::from_utf8_lossy(&resp.body);
                let redacted = crate::http::redact_secret(&raw, req.bearer_token);
                return Err(SiteError::DeployFailure(format!(
                    "{context} failed (HTTP {}): {redacted}",
                    resp.status
                )));
            }
            String::from_utf8(resp.body)
                .map_err(|_| SiteError::DeployFailure(format!("{context}: non-UTF-8 body")))
        }
    }

    fn spawn_mock_cf_server(
        responses: Vec<String>,
    ) -> Result<(u16, thread::JoinHandle<Vec<String>>), SiteError> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| SiteError::DeployFailure(format!("bind failed: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| SiteError::DeployFailure(format!("local_addr failed: {e}")))?
            .port();
        let handle = thread::spawn(move || {
            let mut seen = Vec::new();
            for body in responses {
                let Ok((mut sock, _)) = listener.accept() else {
                    break;
                };
                let _ = sock.set_read_timeout(Some(Duration::from_secs(5)));
                let mut req_buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let mut expected_total: Option<usize> = None;
                while let Ok(n) = sock.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    req_buf.extend_from_slice(&chunk[..n]);
                    if expected_total.is_none()
                        && let Some(pos) = req_buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        let head = String::from_utf8_lossy(&req_buf[..pos]);
                        let cl = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                if k.trim().eq_ignore_ascii_case("content-length") {
                                    v.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        expected_total = Some(pos + 4 + cl);
                    }
                    if let Some(total) = expected_total
                        && req_buf.len() >= total
                    {
                        break;
                    }
                }
                seen.push(String::from_utf8_lossy(&req_buf).into_owned());
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
            }
            seen
        });
        Ok((port, handle))
    }

    fn to_hex(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }

    #[test]
    fn blake3_matches_official_test_vectors() {
        assert_eq!(
            to_hex(&blake3_hash(b"")),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
        );
        assert_eq!(
            to_hex(&blake3_hash(b"abc")),
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
        let two_chunks: Vec<u8> = (0..2048).map(|i| (i % 251) as u8).collect();
        assert_eq!(
            to_hex(&blake3_hash(&two_chunks)),
            "e776b6028c7cd22a4d0ba182a8bf62205d2ef576467e838ed6f2529b85fba24a"
        );
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn json_helpers_parse_cloudflare_envelopes() -> Result<(), SiteError> {
        let token_body = r#"{"result":{"jwt":"header.payload.sig"},"success":true,"errors":[]}"#;
        let token_obj = parse_cf_envelope(token_body, "test", "secret-tok")?;
        assert_eq!(
            cf_result_str(&token_obj, "jwt").as_deref(),
            Some("header.payload.sig")
        );

        let decoy_body =
            r#"{"jwt":"decoy","result":{"id":"real"},"success":true,"errors":[{"jwt":"evil"}]}"#;
        let decoy_obj = parse_cf_envelope(decoy_body, "test", "secret-tok")?;
        assert_eq!(cf_result_str(&decoy_obj, "jwt"), None);
        assert_eq!(cf_result_str(&decoy_obj, "id").as_deref(), Some("real"));

        let missing_body = r#"{"result":["abc123","def456"],"success": true,"errors":[]}"#;
        let missing_obj = parse_cf_envelope(missing_body, "test", "secret-tok")?;
        assert_eq!(
            cf_result_str_array(&missing_obj)?,
            vec!["abc123".to_owned(), "def456".to_owned()]
        );

        let spoofed =
            r#"{"success":false,"errors":[{"message":"\x1b[31m\"success\":true secret-tok"}]}"#;
        let err = parse_cf_envelope(spoofed, "test", "secret-tok")
            .err()
            .ok_or_else(|| SiteError::DeployFailure("expected spoof rejection".to_owned()))?;
        let msg = err.to_string();
        assert!(!msg.contains("secret-tok"), "secret leaked: {msg}");
        assert!(msg.contains("[REDACTED]"), "missing redaction: {msg}");
        Ok(())
    }

    #[test]
    fn json_escape_string_escapes_del_c1_bidi_and_tags() {
        let escaped = json_escape_string("a\u{007F}\u{0085}\u{202E}\u{E0001}b");
        assert_eq!(escaped, "a\\u007f\\u0085\\u202e\\udb40\\udc01b");
    }

    #[test]
    fn secret_token_validator_rejects_injection_chars() {
        assert!(validate_secret_token("cf_valid_token-123", "tok").is_ok());
        assert!(validate_secret_token("", "tok").is_err());
        assert!(validate_secret_token("bad\"token", "tok").is_err());
        assert!(validate_secret_token("bad\ntoken", "tok").is_err());
        assert!(validate_secret_token("bad\\token", "tok").is_err());
    }

    #[test]
    fn collect_deploy_bundle_reads_regular_files_and_enforces_size_cap() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "sn-site-deploy-{}-{nanos}-{seq}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let idx = dir.join("index.html");
        let _ = fs::write(&idx, b"<html>ok</html>");
        assert!(collect_deploy_bundle(&dir).is_ok());
        assert!(crate::read_regular_capped(&idx, 4).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = dir.join("outside.txt");
            let _ = fs::write(&outside, b"secret");
            let bundle = dir.join("bundle");
            let _ = fs::create_dir_all(&bundle);
            let _ = symlink(&outside, bundle.join("leak.html"));
            assert!(collect_deploy_bundle(&bundle).is_err());

            let real_dir = dir.join("real_dir");
            let _ = fs::create_dir_all(real_dir.join("sub"));
            let _ = fs::write(real_dir.join("sub/index.html"), b"<html>ok</html>");
            let sym_ancestor = dir.join("sym_ancestor");
            let _ = symlink(&real_dir, &sym_ancestor);
            assert!(collect_deploy_bundle(&sym_ancestor.join("sub")).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deploy_pages_five_step_flow_switches_tokens_and_encodes_multipart() -> Result<(), SiteError>
    {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "sn-site-mock-cf-{}-{nanos}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("index.html"), b"<html>shulni</html>")?;
        fs::write(
            dir.join("_headers"),
            b"/*\n  X-Content-Type-Options: nosniff\n",
        )?;
        fs::write(dir.join("_redirects"), b"/old /new 301\n")?;

        let bundle = collect_deploy_bundle(&dir)?;
        let only_hash = bundle
            .assets
            .keys()
            .next()
            .cloned()
            .ok_or_else(|| SiteError::DeployFailure("missing asset hash".to_owned()))?;

        let (port, handle) = spawn_mock_cf_server(vec![
            r#"{"result":{"jwt":"upload-jwt-999"},"success":true,"errors":[]}"#.to_owned(),
            format!(r#"{{"result":["{only_hash}"],"success":true,"errors":[]}}"#),
            r#"{"result":null,"success":true,"errors":[]}"#.to_owned(),
            r#"{"result":null,"success":true,"errors":[]}"#.to_owned(),
            r#"{"result":{"id":"dep-42","url":"https://dep-42.shulni.pages.dev"},"success":true,"errors":[]}"#.to_owned(),
        ])?;

        let opts = DeployOptions {
            dir: dir.clone(),
            project: "shulni-dev".to_owned(),
            branch: "main".to_owned(),
            account_id: Some("acct123".to_owned()),
            commit_hash: Some("deadbeef".to_owned()),
            dry_run: false,
        };
        let api_base = format!("https://127.0.0.1:{port}/client/v4");
        let report = deploy_pages_with_transport(
            &opts,
            &bundle,
            &api_base,
            "api-tok-111",
            "acct123",
            &LocalTcpTransport,
        )?;
        assert_eq!(report.uploaded_assets, 1);
        assert_eq!(report.batch_count, 1);
        assert!(report.has_headers);
        assert!(report.has_redirects);
        assert_eq!(report.deployment_id.as_deref(), Some("dep-42"));
        assert_eq!(
            report.deployment_url.as_deref(),
            Some("https://dep-42.shulni.pages.dev")
        );

        let seen = handle
            .join()
            .map_err(|_| SiteError::DeployFailure("mock server panicked".to_owned()))?;
        assert_eq!(seen.len(), 5);
        assert!(seen[0].starts_with(
            "GET /client/v4/accounts/acct123/pages/projects/shulni-dev/upload-token HTTP/1.1"
        ));
        assert!(seen[0].contains("Authorization: Bearer api-tok-111\r\n"));
        assert!(seen[1].starts_with("POST /client/v4/pages/assets/check-missing HTTP/1.1"));
        assert!(seen[1].contains("Authorization: Bearer upload-jwt-999\r\n"));
        assert!(seen[2].starts_with("POST /client/v4/pages/assets/upload HTTP/1.1"));
        assert!(seen[2].contains("Authorization: Bearer upload-jwt-999\r\n"));
        assert!(seen[3].starts_with("POST /client/v4/pages/assets/upsert-hashes HTTP/1.1"));
        assert!(seen[3].contains("Authorization: Bearer upload-jwt-999\r\n"));
        assert!(seen[4].starts_with(
            "POST /client/v4/accounts/acct123/pages/projects/shulni-dev/deployments HTTP/1.1"
        ));
        assert!(seen[4].contains("Authorization: Bearer api-tok-111\r\n"));
        assert!(seen[4].contains("multipart/form-data; boundary="));
        assert!(seen[4].contains("name=\"manifest\"\r\nContent-Type: application/json\r\n\r\n"));
        assert!(seen[4].contains("name=\"branch\"\r\n\r\nmain\r\n"));
        assert!(seen[4].contains("name=\"commit_dirty\"\r\n\r\nfalse\r\n"));
        assert!(seen[4].contains("name=\"commit_hash\"\r\n\r\ndeadbeef\r\n"));
        assert!(seen[4].contains("name=\"_headers\"; filename=\"_headers\""));
        assert!(seen[4].contains("name=\"_redirects\"; filename=\"_redirects\""));

        let bad_opts = DeployOptions {
            project: "../evil".to_owned(),
            ..opts.clone()
        };
        assert!(
            deploy_pages_with_transport(
                &bad_opts,
                &bundle,
                &api_base,
                "api-tok-111",
                "acct123",
                &LocalTcpTransport,
            )
            .is_err()
        );
        let bad_branch = DeployOptions {
            branch: "main\u{202E}".to_owned(),
            ..opts.clone()
        };
        assert!(
            deploy_pages_with_transport(
                &bad_branch,
                &bundle,
                &api_base,
                "api-tok-111",
                "acct123",
                &LocalTcpTransport,
            )
            .is_err()
        );
        let bad_commit = DeployOptions {
            commit_hash: Some("dead\nbeef".to_owned()),
            ..opts
        };
        assert!(
            deploy_pages_with_transport(
                &bad_commit,
                &bundle,
                &api_base,
                "api-tok-111",
                "acct123",
                &LocalTcpTransport,
            )
            .is_err()
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn validate_deploy_metadata_and_sanitize_remote_response_fields() -> Result<(), SiteError> {
        struct StubTransport;
        impl PagesTransport for StubTransport {
            fn send(&self, _req: &HttpRequest<'_>, context: &str) -> Result<String, SiteError> {
                let body = match context {
                    "GET upload-token" => {
                        r#"{"result":{"jwt":"upload-jwt-999"},"success":true,"errors":[]}"#
                    }
                    "POST check-missing" => r#"{"result":[],"success":true,"errors":[]}"#,
                    "POST upsert-hashes" => r#"{"result":null,"success":true,"errors":[]}"#,
                    "POST deployments" => {
                        "{\"result\":{\"id\":\"dep-\\u001b[31m42\\u202e\",\"url\":\"https://dep-42.shulni.pages.dev\\u001b[32m\\ufe00\"},\"success\":true,\"errors\":[]}"
                    }
                    _ => r#"{"result":null,"success":true,"errors":[]}"#,
                };
                Ok(body.to_owned())
            }
        }

        let dir = PathBuf::from("/unused");
        let base_opts = DeployOptions {
            dir,
            project: "shulni-dev".to_owned(),
            branch: "main".to_owned(),
            account_id: Some("acct123".to_owned()),
            commit_hash: Some("deadbeef".to_owned()),
            dry_run: false,
        };
        let bundle = DeployBundle {
            manifest: BTreeMap::from([("/index.html".to_owned(), "a".repeat(32))]),
            assets: BTreeMap::new(),
            headers_path: None,
            redirects_path: None,
        };

        let huge_branch = "b".repeat(crate::cli::MAX_CLI_ARG_BYTES + 1);
        for bad_opts in [
            DeployOptions {
                branch: "main evil".to_owned(),
                ..base_opts.clone()
            },
            DeployOptions {
                branch: huge_branch,
                ..base_opts.clone()
            },
            DeployOptions {
                branch: "main\u{FE00}".to_owned(),
                ..base_opts.clone()
            },
            DeployOptions {
                commit_hash: Some("dead beef".to_owned()),
                ..base_opts.clone()
            },
            DeployOptions {
                commit_hash: Some("dead\u{E0100}beef".to_owned()),
                ..base_opts.clone()
            },
        ] {
            assert!(
                deploy_pages_with_transport(
                    &bad_opts,
                    &bundle,
                    "https://api.cloudflare.com/client/v4",
                    "api-tok-111",
                    "acct123",
                    &StubTransport,
                )
                .is_err()
            );
        }

        let report = deploy_pages_with_transport(
            &base_opts,
            &bundle,
            "https://api.cloudflare.com/client/v4",
            "api-tok-111",
            "acct123",
            &StubTransport,
        )?;
        assert_eq!(report.deployment_id.as_deref(), Some("dep-42"));
        assert_eq!(
            report.deployment_url.as_deref(),
            Some("https://dep-42.shulni.pages.dev")
        );
        Ok(())
    }
}
