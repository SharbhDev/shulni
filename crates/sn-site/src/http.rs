//! Minimal pure-Rust HTTP/1.1 + `rustls` HTTPS client for Cloudflare Pages deployment.
//!
//! Canonical copy lives in `crates/srx-site/src/http.rs` and is mirrored byte-for-byte
//! into `shulni/crates/sn-site/src/http.rs` and `prangri/crates/pn-site/src/core/http.rs`,
//! enforced by `check_trinity_http_parity` in `srx-xtask`.

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_HEADER_BYTES: usize = 64 * 1024;
pub const MAX_RETRIES: usize = 4;
pub const RETRY_BASE_DELAY: Duration = Duration::from_secs(2);
pub const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);
pub const MAX_ERROR_BODY_CHARS: usize = 400;
const MAX_INFORMATIONAL_RESPONSES: usize = 4;
const READ_CHUNK_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

impl Method {
    fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }
}

#[derive(Debug, Clone)]
pub struct HttpRequest<'a> {
    pub method: Method,
    pub url: &'a str,
    pub bearer_token: &'a str,
    pub content_type: Option<&'a str>,
    pub body: &'a [u8],
    pub user_agent: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub retry_after_secs: Option<u64>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct MultipartPart<'a> {
    pub name: &'a str,
    pub filename: Option<&'a str>,
    pub content_type: Option<&'a str>,
    pub data: &'a [u8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHttpsUrl {
    pub host: String,
    pub host_header: String,
    pub port: u16,
    pub path_and_query: String,
}

pub struct HttpsClient {
    tls_config: Arc<ClientConfig>,
    connect_timeout: Duration,
    request_timeout: Duration,
    max_retries: usize,
    retry_base_delay: Duration,
}

impl HttpsClient {
    pub fn new() -> Result<Self, String> {
        // ring is the only allowlisted crypto provider in deny.toml (aws-lc-rs is banned).
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cert_result = rustls_native_certs::load_native_certs();
        let mut first_err: Option<String> = cert_result
            .errors
            .first()
            .map(|e| format!("failed to load OS root certificates: {e}"));
        let mut root_store = RootCertStore::empty();
        let mut added = 0usize;
        for cert in cert_result.certs {
            match root_store.add(cert) {
                Ok(()) => added += 1,
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(format!("failed to parse OS root certificate: {err}"));
                    }
                }
            }
        }
        if added == 0 {
            return Err(first_err.unwrap_or_else(|| {
                "no valid OS root certificates available for TLS verification.".to_owned()
            }));
        }

        let mut tls_config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|err| format!("failed to configure TLS protocol versions: {err}"))?
            .with_root_certificates(root_store)
            .with_no_client_auth();
        tls_config.alpn_protocols = vec![b"http/1.1".to_vec()];

        Ok(Self {
            tls_config: Arc::new(tls_config),
            connect_timeout: CONNECT_TIMEOUT,
            request_timeout: REQUEST_TIMEOUT,
            max_retries: MAX_RETRIES,
            retry_base_delay: RETRY_BASE_DELAY,
        })
    }

    pub fn send_https(&self, req: &HttpRequest<'_>, context: &str) -> Result<String, String> {
        validate_secret_token(req.bearer_token, "authorization token")?;
        validate_header_value(req.user_agent, "User-Agent")?;
        if let Some(ct) = req.content_type {
            validate_header_value(ct, "Content-Type")?;
        }
        let parsed = parse_https_url(req.url)?;
        let server_name = ServerName::try_from(parsed.host.clone()).map_err(|err| {
            redact_secret(
                &format!("{context}: invalid TLS server name: {err}"),
                req.bearer_token,
            )
        })?;

        send_with_retry(
            context,
            req.bearer_token,
            self.max_retries,
            self.retry_base_delay,
            || {
                let deadline = Instant::now()
                    .checked_add(self.request_timeout)
                    .unwrap_or_else(Instant::now);
                let tcp = connect_tcp_with_timeout(
                    &parsed.host,
                    parsed.port,
                    self.connect_timeout,
                    deadline,
                )?;
                let remaining = remaining_timeout(deadline)?;
                tcp.set_read_timeout(Some(remaining))
                    .map_err(|err| format!("failed to set read timeout: {err}"))?;
                tcp.set_write_timeout(Some(remaining))
                    .map_err(|err| format!("failed to set write timeout: {err}"))?;

                let conn = ClientConnection::new(Arc::clone(&self.tls_config), server_name.clone())
                    .map_err(|err| format!("TLS client init failed: {err}"))?;
                let mut tls_stream = StreamOwned::new(conn, tcp);
                let resp = send_http1_over_stream(&mut tls_stream, &parsed, req, deadline)?;
                tls_stream.conn.send_close_notify();
                Ok(resp)
            },
        )
    }
}

pub fn validate_secret_token(token: &str, label: &str) -> Result<(), String> {
    if token.is_empty() {
        return Err(format!("Missing required secret '{label}'."));
    }
    if token.chars().any(|c| {
        matches!(c, '"' | '\\' | '\r' | '\n' | '\0')
            || c.is_control()
            || c.is_whitespace()
            || crate::is_bidi_or_invisible(c)
    }) {
        return Err(format!(
            "Secret '{label}' contains invalid control or quote characters."
        ));
    }
    Ok(())
}

pub fn validate_url_path_segment(segment: &str, label: &str) -> Result<(), String> {
    if segment.is_empty() || segment == "." || segment == ".." {
        return Err(format!("Invalid URL path segment for '{label}'."));
    }
    if segment.chars().any(|c| {
        matches!(c, '/' | '\\' | '?' | '#' | '%')
            || c.is_whitespace()
            || c.is_control()
            || crate::is_bidi_or_invisible(c)
    }) {
        return Err(format!(
            "Invalid URL path segment for '{label}': contains forbidden delimiter or control character."
        ));
    }
    Ok(())
}

pub fn validate_header_value(value: &str, label: &str) -> Result<(), String> {
    if value.chars().any(|c| {
        matches!(c, '\r' | '\n' | '\0') || c.is_control() || crate::is_bidi_or_invisible(c)
    }) {
        return Err(format!(
            "Header '{label}' contains invalid control characters."
        ));
    }
    Ok(())
}

fn validate_disposition_token(value: &str, label: &str, allow_empty: bool) -> Result<(), String> {
    if !allow_empty && value.is_empty() {
        return Err(format!("Multipart field '{label}' must not be empty."));
    }
    if value.chars().any(|c| {
        matches!(c, '\r' | '\n' | '"' | '\\' | '\0')
            || c.is_control()
            || crate::is_bidi_or_invisible(c)
    }) {
        return Err(format!(
            "Multipart field '{label}' contains invalid characters."
        ));
    }
    Ok(())
}

pub fn redact_secret(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        return text.to_owned();
    }
    text.replace(secret, "[REDACTED]")
}

pub fn parse_https_url(url: &str) -> Result<ParsedHttpsUrl, String> {
    let Some(rest) = url.strip_prefix("https://") else {
        return Err("URL must use the https:// scheme.".to_owned());
    };
    if rest
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '#' || crate::is_bidi_or_invisible(c))
    {
        return Err("URL contains invalid control, whitespace, or fragment characters.".to_owned());
    }

    let split_idx = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..split_idx];
    let tail = &rest[split_idx..];

    if authority.is_empty() {
        return Err("URL authority (host) must not be empty.".to_owned());
    }
    if authority.contains('@') {
        return Err("URL must not contain userinfo ('@').".to_owned());
    }

    let (host, port, is_ipv6) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let Some(end_bracket) = after_bracket.find(']') else {
            return Err("URL contains unterminated IPv6 host literal.".to_owned());
        };
        let ip_literal = &after_bracket[..end_bracket];
        if ip_literal.is_empty() || ip_literal.parse::<std::net::Ipv6Addr>().is_err() {
            return Err("URL IPv6 host literal is invalid.".to_owned());
        }
        let port_part = &after_bracket[end_bracket + 1..];
        let port = parse_optional_port(port_part)?;
        (ip_literal.to_owned(), port, true)
    } else if authority.contains('[') || authority.contains(']') {
        return Err("URL authority contains unexpected bracket character.".to_owned());
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        let port = parse_port_digits(p_str)?;
        (h.to_owned(), port, false)
    } else {
        (authority.to_owned(), 443, false)
    };

    if !is_ipv6 {
        let trimmed = host.strip_suffix('.').unwrap_or(&host);
        let valid_labels = !trimmed.is_empty()
            && trimmed.len() <= 253
            && trimmed.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        if !valid_labels {
            return Err("URL host is empty or contains invalid characters.".to_owned());
        }
    }

    let host_header = match (is_ipv6, port) {
        (true, 443) => format!("[{host}]"),
        (true, p) => format!("[{host}]:{p}"),
        (false, 443) => host.clone(),
        (false, p) => format!("{host}:{p}"),
    };

    let path_and_query = if tail.is_empty() {
        "/".to_owned()
    } else if tail.starts_with('?') {
        format!("/{tail}")
    } else {
        tail.to_owned()
    };

    Ok(ParsedHttpsUrl {
        host,
        host_header,
        port,
        path_and_query,
    })
}

fn parse_optional_port(port_part: &str) -> Result<u16, String> {
    if port_part.is_empty() {
        return Ok(443);
    }
    let Some(digits) = port_part.strip_prefix(':') else {
        return Err("URL authority has trailing characters after IPv6 literal.".to_owned());
    };
    parse_port_digits(digits)
}

fn parse_port_digits(digits: &str) -> Result<u16, String> {
    if digits.is_empty()
        || (digits.len() > 1 && digits.starts_with('0'))
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("URL port is invalid.".to_owned());
    }
    let port: u16 = digits
        .parse()
        .map_err(|_| "URL port is out of range.".to_owned())?;
    if port == 0 {
        return Err("URL port must be greater than 0.".to_owned());
    }
    Ok(port)
}

fn connect_tcp_with_timeout(
    host: &str,
    port: u16,
    connect_timeout: Duration,
    deadline: Instant,
) -> Result<TcpStream, String> {
    let addrs = (host, port)
        .to_socket_addrs()
        .map_err(|err| format!("DNS resolution failed for '{host}:{port}': {err}"))?;
    let mut last_err: Option<String> = None;
    for addr in addrs {
        let rem = remaining_timeout(deadline)?;
        let timeout = rem.min(connect_timeout);
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => return Ok(stream),
            Err(err) => last_err = Some(format!("{addr}: {err}")),
        }
    }
    Err(format!(
        "TCP connect failed for '{host}:{port}': {}",
        last_err.unwrap_or_else(|| "no resolved addresses".to_owned())
    ))
}

fn remaining_timeout(deadline: Instant) -> Result<Duration, String> {
    let now = Instant::now();
    if now >= deadline {
        return Err("HTTP request timed out.".to_owned());
    }
    Ok(deadline.duration_since(now))
}

fn send_with_retry<F>(
    context: &str,
    bearer_token: &str,
    max_retries: usize,
    retry_base_delay: Duration,
    mut attempt_fn: F,
) -> Result<String, String>
where
    F: FnMut() -> Result<HttpResponse, String>,
{
    let mut last_err = String::new();
    for attempt in 0..=max_retries {
        match attempt_fn() {
            Ok(resp) => {
                if (200..=299).contains(&resp.status) {
                    return String::from_utf8(resp.body)
                        .map_err(|_| format!("{context} returned non-UTF-8 response body."));
                }
                if (300..=399).contains(&resp.status) {
                    return Err(format!(
                        "{context} rejected HTTP {} redirect to protect authorization token.",
                        resp.status
                    ));
                }
                let raw_body = String::from_utf8_lossy(&resp.body);
                let redacted = redact_secret(&raw_body, bearer_token);
                let scrubbed = crate::cli::sanitize_terminal_text(&redacted);
                let snippet: String = scrubbed.chars().take(MAX_ERROR_BODY_CHARS).collect();
                let msg = format!("{context} failed (HTTP {}): {snippet}", resp.status);
                let retryable =
                    resp.status == 408 || resp.status == 429 || (500..=599).contains(&resp.status);
                if retryable && attempt < max_retries {
                    let delay = match resp.retry_after_secs {
                        Some(secs) => Duration::from_secs(secs).min(MAX_RETRY_DELAY),
                        None => retry_base_delay
                            .saturating_mul(u32::try_from(attempt + 1).unwrap_or(u32::MAX))
                            .min(MAX_RETRY_DELAY),
                    };
                    last_err = msg;
                    if !delay.is_zero() {
                        thread::sleep(delay);
                    }
                    continue;
                }
                return Err(msg);
            }
            Err(err) => {
                let redacted = redact_secret(&format!("{context} failed: {err}"), bearer_token);
                let msg = crate::cli::sanitize_terminal_text(&redacted);
                if attempt < max_retries {
                    let delay = retry_base_delay
                        .saturating_mul(u32::try_from(attempt + 1).unwrap_or(u32::MAX))
                        .min(MAX_RETRY_DELAY);
                    last_err = msg;
                    if !delay.is_zero() {
                        thread::sleep(delay);
                    }
                    continue;
                }
                return Err(msg);
            }
        }
    }
    Err(last_err)
}

pub fn send_http1_over_stream<S: Read + Write>(
    stream: &mut S,
    parsed: &ParsedHttpsUrl,
    req: &HttpRequest<'_>,
    deadline: Instant,
) -> Result<HttpResponse, String> {
    validate_secret_token(req.bearer_token, "authorization token")?;
    validate_header_value(req.user_agent, "User-Agent")?;
    if let Some(ct) = req.content_type {
        validate_header_value(ct, "Content-Type")?;
    }

    let mut head = String::with_capacity(256);
    head.push_str(req.method.as_str());
    head.push(' ');
    head.push_str(&parsed.path_and_query);
    head.push_str(" HTTP/1.1\r\nHost: ");
    head.push_str(&parsed.host_header);
    head.push_str("\r\nUser-Agent: ");
    head.push_str(req.user_agent);
    head.push_str(
        "\r\nAccept: application/json\r\nAccept-Encoding: identity\r\nAuthorization: Bearer ",
    );
    head.push_str(req.bearer_token);
    head.push_str("\r\n");
    if let Some(ct) = req.content_type {
        head.push_str("Content-Type: ");
        head.push_str(ct);
        head.push_str("\r\n");
    }
    if req.method == Method::Post || !req.body.is_empty() {
        head.push_str("Content-Length: ");
        head.push_str(&req.body.len().to_string());
        head.push_str("\r\n");
    }
    head.push_str("Connection: close\r\n\r\n");

    stream
        .write_all(head.as_bytes())
        .map_err(|err| format!("failed to write HTTP request headers: {err}"))?;
    if !req.body.is_empty() {
        stream
            .write_all(req.body)
            .map_err(|err| format!("failed to write HTTP request body: {err}"))?;
    }
    stream
        .flush()
        .map_err(|err| format!("failed to flush HTTP request: {err}"))?;

    let mut reader = BufCursor::new(stream, deadline);
    for _ in 0..=MAX_INFORMATIONAL_RESPONSES {
        let header_bytes = reader.read_until_double_crlf(MAX_HEADER_BYTES)?;
        let header_str = std::str::from_utf8(&header_bytes)
            .map_err(|_| "HTTP response headers are not valid UTF-8.".to_owned())?;
        let parsed_head = parse_response_head(header_str)?;

        if (100..=199).contains(&parsed_head.status) {
            if parsed_head.status == 101 {
                return Err("HTTP 101 Switching Protocols is not supported.".to_owned());
            }
            continue;
        }

        let body = if parsed_head.status == 204 || parsed_head.status == 304 {
            Vec::new()
        } else if parsed_head.chunked {
            reader.read_chunked_body(MAX_RESPONSE_BYTES, MAX_HEADER_BYTES)?
        } else if let Some(len) = parsed_head.content_length {
            reader.read_exact_len(len)?
        } else {
            reader.read_to_eof_capped(MAX_RESPONSE_BYTES)?
        };

        return Ok(HttpResponse {
            status: parsed_head.status,
            retry_after_secs: parsed_head.retry_after_secs,
            body,
        });
    }

    Err(format!(
        "exceeded {MAX_INFORMATIONAL_RESPONSES} informational HTTP 1xx responses."
    ))
}

struct ResponseHead {
    status: u16,
    content_length: Option<usize>,
    chunked: bool,
    retry_after_secs: Option<u64>,
}

fn parse_response_head(raw: &str) -> Result<ResponseHead, String> {
    let mut lines = raw.split("\r\n");
    let Some(status_line) = lines.next() else {
        return Err("HTTP response missing status line.".to_owned());
    };
    let rest = status_line
        .strip_prefix("HTTP/1.1 ")
        .or_else(|| status_line.strip_prefix("HTTP/1.0 "))
        .ok_or_else(|| "HTTP response has unsupported or malformed protocol version.".to_owned())?;
    let bytes = rest.as_bytes();
    if bytes.len() < 3
        || !bytes[0].is_ascii_digit()
        || !bytes[1].is_ascii_digit()
        || !bytes[2].is_ascii_digit()
        || (bytes.len() > 3 && bytes[3] != b' ')
    {
        return Err("HTTP response status code is malformed.".to_owned());
    }
    let status: u16 = rest[..3]
        .parse()
        .map_err(|_| "HTTP response status code is invalid.".to_owned())?;
    if !(100..=599).contains(&status) {
        return Err("HTTP response status code is out of range.".to_owned());
    }

    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    let mut retry_after_secs: Option<u64> = None;

    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, val)) = line.split_once(':') else {
            return Err("HTTP response contains malformed header line.".to_owned());
        };
        if name.is_empty()
            || !name.bytes().all(|b| {
                b.is_ascii_graphic()
                    && !matches!(
                        b,
                        b'(' | b')'
                            | b'<'
                            | b'>'
                            | b'@'
                            | b','
                            | b';'
                            | b':'
                            | b'\\'
                            | b'"'
                            | b'/'
                            | b'['
                            | b']'
                            | b'?'
                            | b'='
                            | b'{'
                            | b'}'
                    )
            })
        {
            return Err("HTTP response contains invalid header name.".to_owned());
        }
        let lower_name = name.to_ascii_lowercase();
        let trimmed_val = val.trim();
        match lower_name.as_str() {
            "content-length" => {
                if trimmed_val.is_empty()
                    || (trimmed_val.len() > 1 && trimmed_val.starts_with('0'))
                    || !trimmed_val.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err("HTTP response has invalid Content-Length header.".to_owned());
                }
                let parsed_u64: u64 = trimmed_val
                    .parse()
                    .map_err(|_| "HTTP response Content-Length overflow.".to_owned())?;
                if parsed_u64 > MAX_RESPONSE_BYTES as u64 {
                    return Err(format!(
                        "HTTP response Content-Length {parsed_u64} exceeds {MAX_RESPONSE_BYTES} byte limit."
                    ));
                }
                let len = usize::try_from(parsed_u64).map_err(|_| {
                    "HTTP response Content-Length exceeds platform limit.".to_owned()
                })?;
                if let Some(prev) = content_length
                    && prev != len
                {
                    return Err("HTTP response has conflicting Content-Length headers.".to_owned());
                }
                content_length = Some(len);
            }
            "transfer-encoding" => {
                if chunked {
                    return Err(
                        "HTTP response contains duplicate Transfer-Encoding headers.".to_owned(),
                    );
                }
                let lower_val = trimmed_val.to_ascii_lowercase();
                if lower_val != "chunked" {
                    let safe_val: String = crate::cli::sanitize_terminal_text(&lower_val)
                        .chars()
                        .take(64)
                        .collect();
                    return Err(format!(
                        "HTTP response uses unsupported Transfer-Encoding '{safe_val}'."
                    ));
                }
                chunked = true;
            }
            "retry-after" => {
                if !trimmed_val.is_empty()
                    && trimmed_val.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(secs) = trimmed_val.parse::<u64>()
                {
                    retry_after_secs = Some(secs.min(MAX_RETRY_DELAY.as_secs()));
                }
            }
            _ => {}
        }
    }

    if chunked && content_length.is_some() {
        return Err(
            "HTTP response must not include both Transfer-Encoding: chunked and Content-Length."
                .to_owned(),
        );
    }

    Ok(ResponseHead {
        status,
        content_length,
        chunked,
        retry_after_secs,
    })
}

struct BufCursor<'a, S> {
    stream: &'a mut S,
    buf: Vec<u8>,
    pos: usize,
    deadline: Instant,
}

impl<'a, S: Read> BufCursor<'a, S> {
    fn new(stream: &'a mut S, deadline: Instant) -> Self {
        Self {
            stream,
            buf: Vec::new(),
            pos: 0,
            deadline,
        }
    }

    fn buffered(&self) -> &[u8] {
        &self.buf[self.pos..]
    }

    fn compact(&mut self) {
        if self.pos > 0 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
    }

    fn fill(&mut self) -> Result<usize, String> {
        let _ = remaining_timeout(self.deadline)?;
        let mut tmp = [0u8; READ_CHUNK_BYTES];
        loop {
            match self.stream.read(&mut tmp) {
                Ok(n) => {
                    if n > 0 {
                        self.buf.extend_from_slice(&tmp[..n]);
                    }
                    return Ok(n);
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(format!("HTTP read failed: {err}")),
            }
        }
    }

    fn read_until_double_crlf(&mut self, max_bytes: usize) -> Result<Vec<u8>, String> {
        self.compact();
        loop {
            let slice = self.buffered();
            if let Some(idx) = slice.windows(4).position(|w| w == b"\r\n\r\n") {
                let out = slice[..idx].to_vec();
                self.pos += idx + 4;
                return Ok(out);
            }
            if slice.len() > max_bytes {
                return Err(format!(
                    "HTTP response headers exceeded {max_bytes} byte limit."
                ));
            }
            let n = self.fill()?;
            if n == 0 {
                return Err("unexpected EOF while reading HTTP response headers.".to_owned());
            }
        }
    }

    fn read_line_crlf(&mut self, max_bytes: usize) -> Result<Vec<u8>, String> {
        self.compact();
        loop {
            let slice = self.buffered();
            if let Some(idx) = slice.windows(2).position(|w| w == b"\r\n") {
                let out = slice[..idx].to_vec();
                self.pos += idx + 2;
                return Ok(out);
            }
            if slice.len() > max_bytes {
                return Err(format!(
                    "HTTP response line exceeded {max_bytes} byte limit."
                ));
            }
            let n = self.fill()?;
            if n == 0 {
                return Err("unexpected EOF while reading HTTP chunk framing.".to_owned());
            }
        }
    }

    fn read_exact_bytes(&mut self, len: usize, out: &mut Vec<u8>) -> Result<(), String> {
        let mut remaining = len;
        while remaining > 0 {
            let avail = self.buffered().len();
            if avail > 0 {
                let take = avail.min(remaining);
                let start = self.pos;
                out.extend_from_slice(&self.buf[start..start + take]);
                self.pos += take;
                remaining -= take;
                continue;
            }
            self.compact();
            let n = self.fill()?;
            if n == 0 {
                return Err("unexpected EOF while reading HTTP response body.".to_owned());
            }
        }
        Ok(())
    }

    fn read_exact_len(&mut self, len: usize) -> Result<Vec<u8>, String> {
        if len > MAX_RESPONSE_BYTES {
            return Err(format!(
                "HTTP response body {len} exceeds {MAX_RESPONSE_BYTES} byte limit."
            ));
        }
        let mut out = Vec::with_capacity(len.min(64 * 1024));
        self.read_exact_bytes(len, &mut out)?;
        Ok(out)
    }

    fn read_to_eof_capped(&mut self, max_bytes: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        loop {
            let avail = self.buffered().len();
            if avail > 0 {
                let next_len = out.len().saturating_add(avail);
                if next_len > max_bytes {
                    return Err(format!(
                        "HTTP response body exceeded {max_bytes} byte limit."
                    ));
                }
                let start = self.pos;
                out.extend_from_slice(&self.buf[start..start + avail]);
                self.pos += avail;
            }
            self.compact();
            let n = self.fill()?;
            if n == 0 {
                return Ok(out);
            }
        }
    }

    fn read_chunked_body(
        &mut self,
        max_body_bytes: usize,
        max_trailer_bytes: usize,
    ) -> Result<Vec<u8>, String> {
        const MAX_HTTP_CHUNKS: usize = 65_536;
        let mut out = Vec::new();
        let mut chunk_count = 0usize;
        loop {
            if chunk_count >= MAX_HTTP_CHUNKS {
                return Err(format!(
                    "HTTP chunked response exceeded {MAX_HTTP_CHUNKS} chunk limit."
                ));
            }
            chunk_count += 1;
            let size_line = self.read_line_crlf(1024)?;
            let size_str = std::str::from_utf8(&size_line)
                .map_err(|_| "HTTP chunk size line is not valid UTF-8.".to_owned())?;
            let hex_part = size_str.split_once(';').map_or(size_str, |(h, _)| h).trim();
            if hex_part.is_empty()
                || hex_part.len() > 16
                || !hex_part.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err("HTTP chunk size is invalid.".to_owned());
            }
            let chunk_len = usize::from_str_radix(hex_part, 16)
                .map_err(|_| "HTTP chunk size overflow.".to_owned())?;

            if chunk_len == 0 {
                let mut trailer_bytes = 0usize;
                loop {
                    let line = self.read_line_crlf(max_trailer_bytes)?;
                    if line.is_empty() {
                        return Ok(out);
                    }
                    trailer_bytes = trailer_bytes.saturating_add(line.len()).saturating_add(2);
                    if trailer_bytes > max_trailer_bytes {
                        return Err(format!(
                            "HTTP chunked trailers exceeded {max_trailer_bytes} byte limit."
                        ));
                    }
                }
            }

            let new_total = out.len().saturating_add(chunk_len);
            if new_total > max_body_bytes {
                return Err(format!(
                    "HTTP chunked response body exceeded {max_body_bytes} byte limit."
                ));
            }
            self.read_exact_bytes(chunk_len, &mut out)?;
            let mut crlf = Vec::with_capacity(2);
            self.read_exact_bytes(2, &mut crlf)?;
            if crlf != b"\r\n" {
                return Err("HTTP chunk missing terminating CRLF.".to_owned());
            }
        }
    }
}

pub fn encode_multipart_form(parts: &[MultipartPart<'_>]) -> Result<(String, Vec<u8>), String> {
    for part in parts {
        validate_disposition_token(part.name, "name", false)?;
        if let Some(filename) = part.filename {
            validate_disposition_token(filename, "filename", false)?;
        }
        if let Some(ct) = part.content_type {
            validate_header_value(ct, "multipart Content-Type")?;
        }
    }

    let mut suffix = 0u64;
    let boundary = loop {
        let candidate = format!("----SrxPagesBoundary{suffix}");
        let needle = candidate.as_bytes();
        let collides = parts
            .iter()
            .any(|part| part.data.windows(needle.len()).any(|w| w == needle));
        if !collides {
            break candidate;
        }
        suffix = suffix.saturating_add(1);
    };

    let mut body = Vec::new();
    for part in parts {
        body.extend_from_slice(b"--");
        body.extend_from_slice(boundary.as_bytes());
        body.extend_from_slice(b"\r\nContent-Disposition: form-data; name=\"");
        body.extend_from_slice(part.name.as_bytes());
        body.push(b'"');
        if let Some(filename) = part.filename {
            body.extend_from_slice(b"; filename=\"");
            body.extend_from_slice(filename.as_bytes());
            body.push(b'"');
        }
        body.extend_from_slice(b"\r\n");
        if let Some(ct) = part.content_type {
            body.extend_from_slice(b"Content-Type: ");
            body.extend_from_slice(ct.as_bytes());
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(part.data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(b"--");
    body.extend_from_slice(boundary.as_bytes());
    body.extend_from_slice(b"--\r\n");

    let content_type = format!("multipart/form-data; boundary={boundary}");
    Ok((content_type, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn spawn_scripted_server(
        responses: Vec<Vec<u8>>,
    ) -> Result<(u16, thread::JoinHandle<Vec<String>>), String> {
        let listener =
            TcpListener::bind("127.0.0.1:0").map_err(|err| format!("bind failed: {err}"))?;
        let port = listener
            .local_addr()
            .map_err(|err| format!("local_addr failed: {err}"))?
            .port();
        let handle = thread::spawn(move || {
            let mut captured = Vec::new();
            for resp in responses {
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
                captured.push(String::from_utf8_lossy(&req_buf).into_owned());
                let _ = sock.write_all(&resp);
                let _ = sock.flush();
            }
            captured
        });
        Ok((port, handle))
    }

    fn local_parsed(port: u16, path_and_query: &str) -> ParsedHttpsUrl {
        ParsedHttpsUrl {
            host: "127.0.0.1".to_owned(),
            host_header: format!("127.0.0.1:{port}"),
            port,
            path_and_query: path_and_query.to_owned(),
        }
    }

    #[test]
    fn parse_https_url_accepts_valid_and_rejects_unsafe() -> Result<(), String> {
        let p = parse_https_url("https://api.cloudflare.com/client/v4/test?x=1")?;
        assert_eq!(p.host, "api.cloudflare.com");
        assert_eq!(p.host_header, "api.cloudflare.com");
        assert_eq!(p.port, 443);
        assert_eq!(p.path_and_query, "/client/v4/test?x=1");

        let p_port = parse_https_url("https://example.com:8443")?;
        assert_eq!(p_port.host_header, "example.com:8443");
        assert_eq!(p_port.port, 8443);
        assert_eq!(p_port.path_and_query, "/");

        let p_v6 = parse_https_url("https://[::1]:9443/upload")?;
        assert_eq!(p_v6.host, "::1");
        assert_eq!(p_v6.host_header, "[::1]:9443");
        assert_eq!(p_v6.port, 9443);

        for bad in [
            "http://api.cloudflare.com/x",
            "https://user:pass@api.cloudflare.com/x",
            "https://api.cloudflare.com/x#frag",
            "https://api.cloudflare.com/x\r\nInject: 1",
            "https://api.cloudflare.com:0/x",
            "https:///nohost",
            "https://api.cloudflare.com:abc/x",
        ] {
            assert!(parse_https_url(bad).is_err(), "expected error for {bad}");
        }
        Ok(())
    }

    #[test]
    fn validate_url_path_segment_blocks_traversal_and_delimiters() {
        assert!(validate_url_path_segment("sharbh-site", "project").is_ok());
        assert!(validate_url_path_segment("0123abcd", "account").is_ok());
        for bad in ["", ".", "..", "a/b", "a\\b", "a?b", "a#b", "a%2fb", "a b"] {
            assert!(
                validate_url_path_segment(bad, "project").is_err(),
                "expected error for {bad}"
            );
        }
    }

    #[test]
    fn multipart_encoder_sets_headers_and_avoids_boundary_collision() -> Result<(), String> {
        let collision_data = b"payload contains ----SrxPagesBoundary0 inside";
        let (ct, body) = encode_multipart_form(&[
            MultipartPart {
                name: "manifest",
                filename: None,
                content_type: Some("application/json"),
                data: collision_data,
            },
            MultipartPart {
                name: "_headers",
                filename: Some("_headers"),
                content_type: Some("text/plain"),
                data: b"/*\n  X-Test: 1\n",
            },
        ])?;
        assert!(ct.contains("boundary=----SrxPagesBoundary1"));
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("Content-Disposition: form-data; name=\"manifest\"\r\nContent-Type: application/json\r\n\r\n"));
        assert!(text.contains("Content-Disposition: form-data; name=\"_headers\"; filename=\"_headers\"\r\nContent-Type: text/plain\r\n\r\n"));
        assert!(text.contains("------SrxPagesBoundary1--\r\n"));
        assert!(
            encode_multipart_form(&[MultipartPart {
                name: "bad\"name",
                filename: None,
                content_type: None,
                data: b"x",
            }])
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn http1_get_and_chunked_post_with_100_continue() -> Result<(), String> {
        let get_resp = b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\n\r\n{\"success\":true}".to_vec();
        let post_resp = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n{\"ok\"\r\n7;ext=1\r\n:true}\n\r\n0\r\nX-Trailer: done\r\n\r\n".to_vec();
        let (port, handle) = spawn_scripted_server(vec![get_resp, post_resp])?;

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut s1 = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
        let r1 = send_http1_over_stream(
            &mut s1,
            &local_parsed(port, "/token"),
            &HttpRequest {
                method: Method::Get,
                url: "https://127.0.0.1/token",
                bearer_token: "secret-tok-1",
                content_type: None,
                body: b"",
                user_agent: "srx-site-test/0.0.1",
            },
            deadline,
        )?;
        assert_eq!(r1.status, 200);
        assert_eq!(r1.body, b"{\"success\":true}");

        let mut s2 = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
        let r2 = send_http1_over_stream(
            &mut s2,
            &local_parsed(port, "/upload"),
            &HttpRequest {
                method: Method::Post,
                url: "https://127.0.0.1/upload",
                bearer_token: "secret-jwt-2",
                content_type: Some("application/json"),
                body: b"[1,2]",
                user_agent: "srx-site-test/0.0.1",
            },
            deadline,
        )?;
        assert_eq!(r2.status, 200);
        assert_eq!(r2.body, b"{\"ok\":true}\n");

        let captured = handle
            .join()
            .map_err(|_| "server thread panicked".to_owned())?;
        assert_eq!(captured.len(), 2);
        assert!(captured[0].contains("GET /token HTTP/1.1\r\n"));
        assert!(captured[0].contains("Authorization: Bearer secret-tok-1\r\n"));
        assert!(captured[1].contains("POST /upload HTTP/1.1\r\n"));
        assert!(captured[1].contains("Authorization: Bearer secret-jwt-2\r\n"));
        assert!(captured[1].contains("Content-Length: 5\r\n"));
        assert!(captured[1].ends_with("[1,2]"));
        Ok(())
    }

    #[test]
    fn http1_rejects_oversize_content_length_and_conflicting_framing() -> Result<(), String> {
        let too_big = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            MAX_RESPONSE_BYTES + 1
        )
        .into_bytes();
        let conflict =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 2\r\n\r\n0\r\n\r\n"
                .to_vec();
        let (port, handle) = spawn_scripted_server(vec![too_big, conflict])?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let req = HttpRequest {
            method: Method::Get,
            url: "https://127.0.0.1/x",
            bearer_token: "tok",
            content_type: None,
            body: b"",
            user_agent: "test",
        };
        let mut s1 = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
        assert!(
            send_http1_over_stream(&mut s1, &local_parsed(port, "/x"), &req, deadline).is_err()
        );
        let mut s2 = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
        assert!(
            send_http1_over_stream(&mut s2, &local_parsed(port, "/x"), &req, deadline).is_err()
        );
        let _ = handle.join();
        Ok(())
    }

    #[test]
    fn retry_policy_handles_503_blocks_302_and_redacts_401() -> Result<(), String> {
        let calls = AtomicUsize::new(0);
        let ok = send_with_retry("GET test", "super-secret-xyz", 2, Duration::ZERO, || {
            let n = calls.fetch_add(1, Ordering::Relaxed);
            if n == 0 {
                Ok(HttpResponse {
                    status: 503,
                    retry_after_secs: Some(0),
                    body: b"busy".to_vec(),
                })
            } else {
                Ok(HttpResponse {
                    status: 200,
                    retry_after_secs: None,
                    body: b"recovered".to_vec(),
                })
            }
        })?;
        assert_eq!(ok, "recovered");
        assert_eq!(calls.load(Ordering::Relaxed), 2);

        let calls_302 = AtomicUsize::new(0);
        let err_302 = send_with_retry("GET redir", "super-secret-xyz", 2, Duration::ZERO, || {
            calls_302.fetch_add(1, Ordering::Relaxed);
            Ok(HttpResponse {
                status: 302,
                retry_after_secs: None,
                body: b"".to_vec(),
            })
        });
        assert!(err_302.is_err());
        assert_eq!(calls_302.load(Ordering::Relaxed), 1);

        let calls_401 = AtomicUsize::new(0);
        let err_401 =
            match send_with_retry("GET auth", "super-secret-xyz", 2, Duration::ZERO, || {
                calls_401.fetch_add(1, Ordering::Relaxed);
                Ok(HttpResponse {
                    status: 401,
                    retry_after_secs: None,
                    body: b"invalid token super-secret-xyz".to_vec(),
                })
            }) {
                Ok(_) => return Err("expected 401 error".to_owned()),
                Err(e) => e,
            };
        assert_eq!(calls_401.load(Ordering::Relaxed), 1);
        assert!(!err_401.contains("super-secret-xyz"));
        assert!(err_401.contains("[REDACTED]"));
        Ok(())
    }

    #[test]
    fn https_client_loads_os_root_certs() -> Result<(), String> {
        let client = HttpsClient::new()?;
        assert_eq!(client.tls_config.alpn_protocols, vec![b"http/1.1".to_vec()]);
        Ok(())
    }

    #[test]
    fn validators_url_headers_and_retries_block_smuggling_and_scrub_secrets() {
        for bad_tok in ["tok\u{009B}x", "tok\u{202E}x", "tok space"] {
            assert!(validate_secret_token(bad_tok, "tok").is_err());
        }
        for bad_seg in ["a\u{009B}b", "a\u{202E}b"] {
            assert!(validate_url_path_segment(bad_seg, "seg").is_err());
        }
        for bad_hdr in ["v\u{009B}", "v\u{202E}"] {
            assert!(validate_header_value(bad_hdr, "hdr").is_err());
            assert!(validate_disposition_token(bad_hdr, "f", false).is_err());
        }

        assert!(parse_https_url("https://[::1]:8443/ok").is_ok());
        for bad_url in [
            "https://example.com:0443/",
            "https://[not-ipv6]/",
            "https://example.com/\u{009B}",
            "https://example.com/\u{202E}",
            "https://a[b]/",
        ] {
            assert!(parse_https_url(bad_url).is_err(), "expected err: {bad_url}");
        }

        assert!(parse_response_head("HTTP/1.1 200 OK\r\nContent-Length : 2").is_err());
        assert!(parse_response_head("HTTP/1.1 200 OK\r\nContent-Length: 02").is_err());
        assert!(
            parse_response_head(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: chunked"
            )
            .is_err()
        );
        let te_err = parse_response_head(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: \x1b[31mSRX-SECRET:te_canary",
        )
        .err()
        .unwrap_or_default();
        assert!(
            te_err.contains("[REDACTED:K-INV-12]"),
            "unexpected: {te_err}"
        );
        assert!(!te_err.contains("te_canary"), "leaked secret: {te_err}");
        assert!(!te_err.contains('\x1b'));

        let retry_err = send_with_retry("GET test", "tok-1", 0, Duration::ZERO, || {
            Ok(HttpResponse {
                status: 500,
                retry_after_secs: None,
                body: b"\x1b[31m\xe2\x80\xae SRX-SECRET:body_canary".to_vec(),
            })
        })
        .err()
        .unwrap_or_default();
        assert!(
            retry_err.contains("[REDACTED:K-INV-12]"),
            "unexpected: {retry_err}"
        );
        assert!(!retry_err.contains("body_canary"), "leaked: {retry_err}");
        assert!(!retry_err.contains('\x1b') && !retry_err.contains('\u{202E}'));
    }
}
