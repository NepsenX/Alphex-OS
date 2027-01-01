//! `alphex-http` — dependency-free HTTP/1.1 + URL parsing core for Blood Browser.
//!
//! This crate performs strict, bounded parsing of HTTP/1.1 request/response
//! messages and absolute `http`/`https` URLs. It deliberately contains no
//! networking, TLS, or rendering logic so it can be exercised on the host with
//! the stable `rustc --test` harness.
//!
//! Design goals:
//! - Never panic on arbitrary input.
//! - Enforce caller-supplied byte/count limits.
//! - Reject header injection (NUL/CR/LF) and request smuggling primitives
//!   (conflicting `Content-Length`, unsupported `Transfer-Encoding`).
//! - Produce canonical URL strings that round-trip through [`parse_url`].

use std::fmt;

/// Maximum accepted URL length in bytes.
pub const MAX_URL_LEN: usize = 2048;

/// Maximum accepted request/response target length in bytes.
pub const MAX_TARGET_LEN: usize = 4096;

/// Maximum accepted method token length in bytes.
pub const MAX_METHOD_LEN: usize = 32;

/// Maximum accepted header-name length in bytes.
pub const MAX_HEADER_NAME_LEN: usize = 256;

/// Maximum accepted header-value length in bytes.
pub const MAX_HEADER_VALUE_LEN: usize = 8192;

/// Errors returned by all parsers in this crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    InvalidMethod,
    InvalidVersion,
    InvalidStatus,
    MissingHeaderTerminator,
    HeaderTooLarge,
    TooManyHeaders,
    InvalidHeaderName,
    InvalidHeaderValue,
    InvalidContentLength,
    BodyTooLarge,
    InvalidUrl,
    UnsupportedScheme,
    UnsupportedTransferEncoding,
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            HttpError::InvalidMethod => "invalid HTTP method token",
            HttpError::InvalidVersion => "invalid HTTP version or request line",
            HttpError::InvalidStatus => "invalid HTTP response status code",
            HttpError::MissingHeaderTerminator => "missing CRLFCRLF header terminator",
            HttpError::HeaderTooLarge => "header section exceeds configured byte limit",
            HttpError::TooManyHeaders => "header count exceeds configured limit",
            HttpError::InvalidHeaderName => "invalid header name",
            HttpError::InvalidHeaderValue => "invalid header value",
            HttpError::InvalidContentLength => "invalid, conflicting, or truncated Content-Length",
            HttpError::BodyTooLarge => "message body exceeds configured limit",
            HttpError::InvalidUrl => "invalid URL",
            HttpError::UnsupportedScheme => "unsupported URL scheme (only http and https)",
            HttpError::UnsupportedTransferEncoding => {
                "unsupported Transfer-Encoding (chunked bodies are not supported)"
            }
        };
        f.write_str(msg)
    }
}

impl std::error::Error for HttpError {}

/// Byte/resource limits applied while parsing messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpLimits {
    /// Maximum size in bytes of the header section (request/status line + headers,
    /// excluding the terminating CRLFCRLF).
    pub max_header_bytes: usize,
    /// Maximum number of header fields.
    pub max_headers: usize,
    /// Maximum accepted Content-Length / body size in bytes.
    pub max_body_bytes: usize,
}

impl Default for HttpLimits {
    fn default() -> Self {
        Self {
            max_header_bytes: 16 * 1024,
            max_headers: 100,
            max_body_bytes: 1024 * 1024,
        }
    }
}

/// HTTP method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
    Post,
    Put,
    Delete,
    Options,
    Other(String),
}

impl Method {
    /// Parse a method token. The token must be non-empty, ASCII, at most
    /// [`MAX_METHOD_LEN`] bytes, and contain only RFC 9110 `tchar` characters.
    pub fn parse(token: &str) -> Result<Self, HttpError> {
        if token.is_empty() || token.len() > MAX_METHOD_LEN {
            return Err(HttpError::InvalidMethod);
        }
        if !token.bytes().all(is_tchar) {
            return Err(HttpError::InvalidMethod);
        }
        Ok(match token {
            "GET" => Method::Get,
            "HEAD" => Method::Head,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "DELETE" => Method::Delete,
            "OPTIONS" => Method::Options,
            other => Method::Other(other.to_owned()),
        })
    }

    /// Canonical method token string.
    pub fn as_str(&self) -> &str {
        match self {
            Method::Get => "GET",
            Method::Head => "HEAD",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Delete => "DELETE",
            Method::Options => "OPTIONS",
            Method::Other(s) => s.as_str(),
        }
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A single header field. `name` is always lowercase; `value` is trimmed of
/// leading/trailing SP/HTAB and contains no NUL/CR/LF or control characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub name: String,
    pub value: String,
}

impl Header {
    pub fn new(name: &str, value: &str) -> Result<Self, HttpError> {
        let name = normalize_header_name(name.as_bytes())?;
        let value = normalize_header_value(value.as_bytes())?;
        Ok(Self { name, value })
    }
}

/// Parsed request line / status line version is represented as a string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestLine {
    pub method: Method,
    pub target: String,
    pub version: String,
}

/// Parsed HTTP request with bounded body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub target: String,
    pub version: String,
    pub headers: Vec<Header>,
    pub body: Vec<u8>,
}

impl Request {
    /// Case-insensitive header lookup returning the first matching value.
    pub fn header(&self, name: &str) -> Option<&str> {
        let needle = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|h| h.name == needle)
            .map(|h| h.value.as_str())
    }
}

/// Parsed HTTP response with bounded body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<Header>,
    pub body: Vec<u8>,
}

impl Response {
    /// Case-insensitive header lookup returning the first matching value.
    pub fn header(&self, name: &str) -> Option<&str> {
        let needle = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|h| h.name == needle)
            .map(|h| h.value.as_str())
    }
}

/// Small case-insensitive header collection helper.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeaderMap {
    entries: Vec<Header>,
}

impl HeaderMap {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn from_headers(headers: Vec<Header>) -> Self {
        Self { entries: headers }
    }

    /// Insert a header. Name is normalized to lowercase, value trimmed.
    pub fn insert(&mut self, name: &str, value: &str) -> Result<(), HttpError> {
        self.entries.push(Header::new(name, value)?);
        Ok(())
    }

    /// Append an already-validated header.
    pub fn append(&mut self, header: Header) {
        self.entries.push(header);
    }

    /// First value for `name`, matched ASCII case-insensitively.
    pub fn get(&self, name: &str) -> Option<&str> {
        let needle = name.to_ascii_lowercase();
        self.entries
            .iter()
            .find(|h| h.name == needle)
            .map(|h| h.value.as_str())
    }

    /// All values for `name`, matched ASCII case-insensitively.
    pub fn get_all(&self, name: &str) -> Vec<&str> {
        let needle = name.to_ascii_lowercase();
        self.entries
            .iter()
            .filter(|h| h.name == needle)
            .map(|h| h.value.as_str())
            .collect()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Header> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn as_slice(&self) -> &[Header] {
        &self.entries
    }
}

impl From<Vec<Header>> for HeaderMap {
    fn from(headers: Vec<Header>) -> Self {
        Self::from_headers(headers)
    }
}

// --- Implementation helpers -------------------------------------------------

fn is_tchar(b: u8) -> bool {
    matches!(b,
        b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.'
        | b'^' | b'_' | b'`' | b'|' | b'~'
        | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z')
}

fn split_head<'a>(bytes: &'a [u8], limits: &HttpLimits) -> Result<(&'a [u8], &'a [u8]), HttpError> {
    let mut term = None;
    if bytes.len() >= 4 {
        for i in 0..=bytes.len() - 4 {
            if &bytes[i..i + 4] == b"\r\n\r\n" {
                term = Some(i);
                break;
            }
        }
    }
    let term = term.ok_or(HttpError::MissingHeaderTerminator)?;
    if term > limits.max_header_bytes {
        return Err(HttpError::HeaderTooLarge);
    }
    Ok((&bytes[..term], &bytes[term + 4..]))
}

fn normalize_header_name(raw: &[u8]) -> Result<String, HttpError> {
    if raw.is_empty() || raw.len() > MAX_HEADER_NAME_LEN {
        return Err(HttpError::InvalidHeaderName);
    }
    if !raw.iter().all(|&b| is_tchar(b)) {
        return Err(HttpError::InvalidHeaderName);
    }
    let lowered: Vec<u8> = raw.iter().map(|b| b.to_ascii_lowercase()).collect();
    String::from_utf8(lowered).map_err(|_| HttpError::InvalidHeaderName)
}

fn normalize_header_value(raw: &[u8]) -> Result<String, HttpError> {
    let mut start = 0;
    let mut end = raw.len();
    while start < end && (raw[start] == b' ' || raw[start] == b'\t') {
        start += 1;
    }
    while end > start && (raw[end - 1] == b' ' || raw[end - 1] == b'\t') {
        end -= 1;
    }
    let trimmed = &raw[start..end];
    if trimmed.len() > MAX_HEADER_VALUE_LEN {
        return Err(HttpError::InvalidHeaderValue);
    }
    for &b in trimmed {
        if b == b'\t' {
            continue;
        }
        if b < 0x20 || b == 0x7f {
            return Err(HttpError::InvalidHeaderValue);
        }
    }
    String::from_utf8(trimmed.to_vec()).map_err(|_| HttpError::InvalidHeaderValue)
}

fn parse_header_line(line: &str) -> Result<Header, HttpError> {
    let bytes = line.as_bytes();
    let colon = bytes
        .iter()
        .position(|&b| b == b':')
        .ok_or(HttpError::InvalidHeaderName)?;
    let name = normalize_header_name(&bytes[..colon])?;
    let value = normalize_header_value(&bytes[colon + 1..])?;
    Ok(Header { name, value })
}

fn parse_headers(lines: &[&str], limits: &HttpLimits) -> Result<Vec<Header>, HttpError> {
    if lines.len() > limits.max_headers {
        return Err(HttpError::TooManyHeaders);
    }
    let mut headers = Vec::with_capacity(lines.len());
    for line in lines {
        headers.push(parse_header_line(line)?);
    }
    Ok(headers)
}

fn parse_request_line(line: &str) -> Result<RequestLine, HttpError> {
    let mut parts = line.split(' ');
    let method_s = parts.next().ok_or(HttpError::InvalidMethod)?;
    let target_s = parts.next().ok_or(HttpError::InvalidVersion)?;
    let version_s = parts.next().ok_or(HttpError::InvalidVersion)?;
    if parts.next().is_some() {
        return Err(HttpError::InvalidVersion);
    }
    let method = Method::parse(method_s)?;
    if target_s.is_empty() || target_s.len() > MAX_TARGET_LEN {
        return Err(HttpError::InvalidUrl);
    }
    if target_s
        .bytes()
        .any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err(HttpError::InvalidUrl);
    }
    let version = normalize_version(version_s)?;
    Ok(RequestLine {
        method,
        target: target_s.to_owned(),
        version,
    })
}

fn normalize_version(version: &str) -> Result<String, HttpError> {
    match version {
        "HTTP/1.1" => Ok("HTTP/1.1".to_owned()),
        "HTTP/1.0" => Ok("HTTP/1.0".to_owned()),
        _ => Err(HttpError::InvalidVersion),
    }
}

fn parse_content_length(headers: &[Header], limits: &HttpLimits) -> Result<usize, HttpError> {
    for h in headers {
        if h.name == "transfer-encoding" {
            let lower = h.value.to_ascii_lowercase();
            if lower.split(',').any(|part| part.trim() == "chunked") {
                return Err(HttpError::UnsupportedTransferEncoding);
            }
            return Err(HttpError::UnsupportedTransferEncoding);
        }
    }

    let mut declared: Option<u64> = None;
    for h in headers {
        if h.name != "content-length" {
            continue;
        }
        let raw = h.value.trim();
        if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
            return Err(HttpError::InvalidContentLength);
        }
        let mut n: u64 = 0;
        for b in raw.bytes() {
            n = n
                .checked_mul(10)
                .and_then(|v| v.checked_add(u64::from(b - b'0')))
                .ok_or(HttpError::InvalidContentLength)?;
        }
        match declared {
            Some(prev) if prev != n => return Err(HttpError::InvalidContentLength),
            _ => declared = Some(n),
        }
    }

    let len = declared.unwrap_or(0);
    let max = limits.max_body_bytes as u64;
    if len > max {
        return Err(HttpError::BodyTooLarge);
    }
    usize::try_from(len).map_err(|_| HttpError::InvalidContentLength)
}

fn extract_body<'a>(
    body_bytes: &'a [u8],
    headers: &[Header],
    limits: &HttpLimits,
) -> Result<Vec<u8>, HttpError> {
    let len = parse_content_length(headers, limits)?;
    if body_bytes.len() < len {
        return Err(HttpError::InvalidContentLength);
    }
    Ok(body_bytes[..len].to_vec())
}

/// Parse an HTTP/1.x request from a complete byte buffer.
///
/// The buffer contains the header section, the terminating `\r\n\r\n`, and
/// (optionally) a body whose length is given by `Content-Length`.
pub fn parse_request(bytes: &[u8], limits: &HttpLimits) -> Result<Request, HttpError> {
    let (head, body_bytes) = split_head(bytes, limits)?;
    let head_str = std::str::from_utf8(head).map_err(|_| HttpError::InvalidVersion)?;

    let mut lines = head_str.split("\r\n");
    let request_line = lines.next().ok_or(HttpError::InvalidMethod)?;
    let parsed_line = parse_request_line(request_line)?;
    let header_lines: Vec<&str> = lines.collect();
    let headers = parse_headers(&header_lines, limits)?;
    let body = extract_body(body_bytes, &headers, limits)?;

    Ok(Request {
        method: parsed_line.method,
        target: parsed_line.target,
        version: parsed_line.version,
        headers,
        body,
    })
}

fn parse_status_line(line: &str) -> Result<(u16, String), HttpError> {
    let bytes = line.as_bytes();
    // Minimum: "HTTP/1.1 200" (12 bytes)
    if bytes.len() < 12 {
        return Err(HttpError::InvalidStatus);
    }
    let sp1 = 8;
    if bytes[sp1] != b' ' {
        return Err(HttpError::InvalidVersion);
    }
    let version = std::str::from_utf8(&bytes[..sp1]).map_err(|_| HttpError::InvalidVersion)?;
    normalize_version(version)?;
    let status_part = &bytes[sp1 + 1..];
    if status_part.len() < 3 {
        return Err(HttpError::InvalidStatus);
    }
    let code_bytes = &status_part[..3];
    if !code_bytes.iter().all(|b| b.is_ascii_digit()) {
        return Err(HttpError::InvalidStatus);
    }
    let status = (code_bytes[0] - b'0') as u16 * 100
        + (code_bytes[1] - b'0') as u16 * 10
        + (code_bytes[2] - b'0') as u16;
    if !(100..=599).contains(&status) {
        return Err(HttpError::InvalidStatus);
    }
    let reason = if status_part.len() == 3 {
        String::new()
    } else if status_part[3] == b' ' {
        let r = &status_part[4..];
        if r.iter()
            .any(|&b| (b < 0x20 && b != b'\t') || b == 0x7f)
        {
            return Err(HttpError::InvalidHeaderValue);
        }
        String::from_utf8(r.to_vec()).map_err(|_| HttpError::InvalidHeaderValue)?
    } else {
        return Err(HttpError::InvalidStatus);
    };
    Ok((status, reason))
}

/// Parse an HTTP/1.x response message.
pub fn parse_response(bytes: &[u8], limits: &HttpLimits) -> Result<Response, HttpError> {
    let (head, body_bytes) = split_head(bytes, limits)?;
    let head_str = std::str::from_utf8(head).map_err(|_| HttpError::InvalidVersion)?;

    let mut lines = head_str.split("\r\n");
    let status_line = lines.next().ok_or(HttpError::InvalidStatus)?;
    let (status, reason) = parse_status_line(status_line)?;
    let header_lines: Vec<&str> = lines.collect();
    let headers = parse_headers(&header_lines, limits)?;
    let body = extract_body(body_bytes, &headers, limits)?;

    Ok(Response {
        status,
        reason,
        headers,
        body,
    })
}

// --- URL parsing ------------------------------------------------------------

/// Parsed absolute `http`/`https` URL.
///
/// IPv6 hosts are stored without brackets (e.g. `::1`); [`Url::to_string`]
/// re-adds brackets. Userinfo (`user:pass@host`) is not supported and is
/// rejected. Fragments are parsed and discarded. Explicit default ports are
/// normalized away in the canonical string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path: String,
    pub query: Option<String>,
}

impl Url {
    pub fn default_port(&self) -> u16 {
        match self.scheme.as_str() {
            "https" => 443,
            _ => 80,
        }
    }

    pub fn is_default_port(&self) -> bool {
        self.port == self.default_port()
    }

    pub fn host_for_authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        }
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}://{}", self.scheme, self.host_for_authority())?;
        if !self.is_default_port() {
            write!(f, ":{}", self.port)?;
        }
        write!(f, "{}", self.path)?;
        if let Some(q) = &self.query {
            write!(f, "?{}", q)?;
        }
        Ok(())
    }
}

/// Parse an absolute `http://` or `https://` URL with strict validation.
pub fn parse_url(input: &str) -> Result<Url, HttpError> {
    if input.is_empty() || input.len() > MAX_URL_LEN {
        return Err(HttpError::InvalidUrl);
    }
    let bytes = input.as_bytes();
    // Reject any whitespace, control characters, or DEL anywhere.
    if bytes.iter().any(|&b| b <= 0x20 || b == 0x7f) {
        return Err(HttpError::InvalidUrl);
    }

    let scheme_end = bytes
        .iter()
        .position(|&b| b == b':')
        .ok_or(HttpError::InvalidUrl)?;
    let scheme_raw = &input[..scheme_end];
    if scheme_raw.is_empty()
        || !scheme_raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        || !scheme_raw.as_bytes()[0].is_ascii_alphabetic()
    {
        return Err(HttpError::InvalidUrl);
    }
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(HttpError::UnsupportedScheme);
    }
    let after_scheme = &bytes[scheme_end + 1..];
    if !after_scheme.starts_with(b"//") {
        return Err(HttpError::InvalidUrl);
    }
    let rest = &input[scheme_end + 3..];

    let auth_end = rest
        .find(|c| matches!(c, '/' | '?' | '#'))
        .unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let remainder = &rest[auth_end..];
    if authority.is_empty() {
        return Err(HttpError::InvalidUrl);
    }
    if authority.contains('@') {
        return Err(HttpError::InvalidUrl);
    }

    let (host_raw, port_opt, is_ipv6) = if let Some(stripped) = authority.strip_prefix('[') {
        let close = stripped.find(']').ok_or(HttpError::InvalidUrl)?;
        let inner = &stripped[..close];
        if inner.is_empty() || !inner.bytes().all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.') {
            return Err(HttpError::InvalidUrl);
        }
        if !valid_ipv6(inner) {
            return Err(HttpError::InvalidUrl);
        }
        let tail = &stripped[close + 1..];
        let port = if tail.is_empty() {
            None
        } else if let Some(p) = tail.strip_prefix(':') {
            Some(p)
        } else {
            return Err(HttpError::InvalidUrl);
        };
        (inner.to_ascii_lowercase(), port, true)
    } else {
        let colon_count = authority.bytes().filter(|&b| b == b':').count();
        let (h, p) = match colon_count {
            0 => (authority, None),
            1 => {
                let idx = authority.find(':').unwrap_or(authority.len());
                (&authority[..idx], Some(&authority[idx + 1..]))
            }
            _ => return Err(HttpError::InvalidUrl),
        };
        (h.to_ascii_lowercase(), p, false)
    };

    if host_raw.is_empty() {
        return Err(HttpError::InvalidUrl);
    }
    if !is_ipv6 && !valid_hostname(&host_raw) {
        return Err(HttpError::InvalidUrl);
    }

    let default_port = if scheme == "https" { 443u16 } else { 80u16 };
    let port = match port_opt {
        None => default_port,
        Some("") => return Err(HttpError::InvalidUrl),
        Some(p) => {
            if !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(HttpError::InvalidUrl);
            }
            let mut v: u32 = 0;
            for b in p.bytes() {
                v = v * 10 + u32::from(b - b'0');
                if v > 65535 {
                    return Err(HttpError::InvalidUrl);
                }
            }
            if v == 0 {
                return Err(HttpError::InvalidUrl);
            }
            v as u16
        }
    };

    // Strip fragment, then split query.
    let without_fragment = match remainder.find('#') {
        Some(i) => &remainder[..i],
        None => remainder,
    };
    let (path_raw, query) = match without_fragment.find('?') {
        Some(i) => {
            let q = &without_fragment[i + 1..];
            (&without_fragment[..i], Some(q.to_owned()))
        }
        None => (without_fragment, None),
    };
    let path = if path_raw.is_empty() {
        "/".to_owned()
    } else {
        if !path_raw.starts_with('/') {
            return Err(HttpError::InvalidUrl);
        }
        path_raw.to_owned()
    };

    Ok(Url {
        scheme,
        host: host_raw,
        port,
        path,
        query,
    })
}

/// Validates a bracketed IPv6 literal (without brackets).
fn valid_ipv6(host: &str) -> bool {
    if let Some((left, right)) = host.split_once("::") {
        // Only one `::` compression is allowed.
        if right.contains("::") {
            return false;
        }
        let Some(left_count) = count_ipv6_groups(left, false) else {
            return false;
        };
        let Some(right_count) = count_ipv6_groups(right, true) else {
            return false;
        };
        // `::` must stand for at least one 16-bit group.
        left_count + right_count <= 7
    } else {
        count_ipv6_groups(host, true) == Some(8)
    }
}

/// Counts 16-bit groups in one side of an IPv6 literal. A trailing dotted
/// quad counts as two groups.
fn count_ipv6_groups(side: &str, allow_ipv4_at_end: bool) -> Option<usize> {
    if side.is_empty() {
        return Some(0);
    }
    let parts: Vec<&str> = side.split(':').collect();
    let mut count = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            return None;
        }
        if allow_ipv4_at_end && i + 1 == parts.len() && part.contains('.') {
            if !valid_ipv4(part) {
                return None;
            }
            count += 2;
        } else {
            if part.len() > 4 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            count += 1;
        }
    }
    Some(count)
}

fn valid_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    parts.iter().all(|part| {
        !part.is_empty()
            && part.len() <= 3
            && part.bytes().all(|b| b.is_ascii_digit())
            && part.parse::<u16>().is_ok_and(|v| v <= 255)
    })
}

fn valid_hostname(host: &str) -> bool {
    if host.len() > 253 {
        return false;
    }
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        let lb = label.as_bytes();
        if lb[0] == b'-' || lb[lb.len() - 1] == b'-' {
            return false;
        }
        if !lb.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-') {
            return false;
        }
    }
    true
}

// --- Tests ------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn lim() -> HttpLimits {
        HttpLimits::default()
    }

    #[test]
    fn valid_get_request() {
        let raw = b"GET /index.html HTTP/1.1\r\nHost: example.com\r\nUser-Agent: blood/1.0\r\n\r\n";
        let req = parse_request(raw, &lim()).unwrap();
        assert_eq!(req.method, Method::Get);
        assert_eq!(req.target, "/index.html");
        assert_eq!(req.version, "HTTP/1.1");
        assert_eq!(req.headers.len(), 2);
        assert_eq!(req.header("HOST"), Some("example.com"));
        assert!(req.body.is_empty());
    }

    #[test]
    fn header_lowercase_and_trim() {
        let raw = b"GET / HTTP/1.1\r\nX-CuStOm: \t  value with spaces  \t\r\n\r\n";
        let req = parse_request(raw, &lim()).unwrap();
        assert_eq!(req.headers[0].name, "x-custom");
        assert_eq!(req.headers[0].value, "value with spaces");
    }

    #[test]
    fn post_body_content_length() {
        let raw = b"POST /echo HTTP/1.1\r\nContent-Length: 11\r\n\r\nhello world";
        let req = parse_request(raw, &lim()).unwrap();
        assert_eq!(req.method, Method::Post);
        assert_eq!(req.body, b"hello world");
        assert_eq!(req.header("content-length"), Some("11"));
    }

    #[test]
    fn binary_body_and_extra_bytes_ignored() {
        let raw = b"PUT /bin HTTP/1.0\r\nContent-Length: 4\r\n\r\n\x00\x01\xfe\xffEXTRA";
        let req = parse_request(raw, &lim()).unwrap();
        assert_eq!(req.version, "HTTP/1.0");
        assert_eq!(req.body, vec![0x00, 0x01, 0xfe, 0xff]);
    }

    #[test]
    fn bad_request_line() {
        for raw in [
            &b"GET /\r\n\r\n"[..],
            &b"GET / HTTP/2.0\r\n\r\n"[..],
            &b"GET / HTTP/1.1 extra\r\n\r\n"[..],
            &b" GET / HTTP/1.1\r\n\r\n"[..],
            &b"GE(T) / HTTP/1.1\r\n\r\n"[..],
        ] {
            assert!(parse_request(raw, &lim()).is_err(), "raw={raw:?}");
        }
        assert_eq!(
            parse_request(b"GET / HTTP/2.0\r\n\r\n", &lim()),
            Err(HttpError::InvalidVersion)
        );
        assert_eq!(
            parse_request(b"G@T / HTTP/1.1\r\n\r\n", &lim()),
            Err(HttpError::InvalidMethod)
        );
    }

    #[test]
    fn missing_crlfcrlf_terminator() {
        assert_eq!(
            parse_request(b"GET / HTTP/1.1\r\nHost: x\r\n", &lim()),
            Err(HttpError::MissingHeaderTerminator)
        );
        assert_eq!(
            parse_request(b"GET / HTTP/1.1\nHost: x\n\n", &lim()),
            Err(HttpError::MissingHeaderTerminator)
        );
        assert_eq!(parse_request(b"", &lim()), Err(HttpError::MissingHeaderTerminator));
        assert_eq!(parse_request(b"GET", &lim()), Err(HttpError::MissingHeaderTerminator));
    }

    #[test]
    fn header_section_too_large() {
        let raw = b"GET / HTTP/1.1\r\nX-Big: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n\r\n";
        let limits = HttpLimits {
            max_header_bytes: 20,
            ..lim()
        };
        assert_eq!(parse_request(raw, &limits), Err(HttpError::HeaderTooLarge));

        let mut many = Vec::from(&b"GET / HTTP/1.1\r\n"[..]);
        for i in 0..20 {
            many.extend_from_slice(format!("X-{i}: v\r\n").as_bytes());
        }
        many.extend_from_slice(b"\r\n");
        let byte_limits = HttpLimits {
            max_header_bytes: 100,
            max_headers: 100,
            ..lim()
        };
        assert_eq!(
            parse_request(&many, &byte_limits),
            Err(HttpError::HeaderTooLarge)
        );
    }

    #[test]
    fn too_many_headers() {
        let mut raw = Vec::from(&b"GET / HTTP/1.1\r\n"[..]);
        for i in 0..5 {
            raw.extend_from_slice(format!("X-H{i}: v\r\n").as_bytes());
        }
        raw.extend_from_slice(b"\r\n");
        let limits = HttpLimits {
            max_headers: 4,
            ..lim()
        };
        assert_eq!(parse_request(&raw, &limits), Err(HttpError::TooManyHeaders));
        // Exactly at the limit is fine.
        let limits_ok = HttpLimits {
            max_headers: 5,
            ..lim()
        };
        assert_eq!(parse_request(&raw, &limits_ok).unwrap().headers.len(), 5);
    }

    #[test]
    fn invalid_header_names() {
        for raw in [
            &b"GET / HTTP/1.1\r\nBad Name: v\r\n\r\n"[..],
            &b"GET / HTTP/1.1\r\n: v\r\n\r\n"[..],
            &b"GET / HTTP/1.1\r\nNoColonHere\r\n\r\n"[..],
            &b"GET / HTTP/1.1\r\nX-A\rB: v\r\n\r\n"[..],
            &b"GET / HTTP/1.1\r\nX-A\nB: v\r\n\r\n"[..],
            &b"GET / HTTP/1.1\r\nX-A\0B: v\r\n\r\n"[..],
            &b"GET / HTTP/1.1\r\nBad(Name): v\r\n\r\n"[..],
        ] {
            let err = parse_request(raw, &lim()).unwrap_err();
            assert!(
                matches!(err, HttpError::InvalidHeaderName | HttpError::InvalidHeaderValue),
                "raw={raw:?} err={err:?}"
            );
        }
    }

    #[test]
    fn invalid_header_value_injection() {
        for raw in [
            &b"GET / HTTP/1.1\r\nX-A: val\rue\r\n\r\n"[..],
            &b"GET / HTTP/1.1\r\nX-A: val\nue\r\n\r\n"[..],
            &b"GET / HTTP/1.1\r\nX-A: val\0ue\r\n\r\n"[..],
            &b"GET / HTTP/1.1\r\nX-A: val\x01ue\r\n\r\n"[..],
            &b"GET / HTTP/1.1\r\nX-A: val\x7fue\r\n\r\n"[..],
        ] {
            let err = parse_request(raw, &lim()).unwrap_err();
            assert!(
                matches!(err, HttpError::InvalidHeaderValue | HttpError::InvalidHeaderName),
                "raw={raw:?} err={err:?}"
            );
        }
    }

    #[test]
    fn obs_fold_continuation_lines_are_rejected() {
        for raw in [
            &b"GET / HTTP/1.1\r\nHost: example.com\r\n folded\r\n\r\n"[..],
            &b"GET / HTTP/1.1\r\nHost: example.com\r\n\tfolded: x\r\n\r\n"[..],
        ] {
            assert!(parse_request(raw, &lim()).is_err(), "raw={raw:?}");
        }
        assert!(parse_response(
            b"HTTP/1.1 200 OK\r\nX: a\r\n b\r\n\r\n",
            &lim()
        )
        .is_err());
    }

    #[test]
    fn invalid_content_length_values() {
        for v in ["abc", "-1", "+5", "1.5", "0x10", "5 5", "99999999999999999999999999", ""] {
            let raw = format!("POST / HTTP/1.1\r\nContent-Length: {v}\r\n\r\n");
            assert_eq!(
                parse_request(raw.as_bytes(), &lim()),
                Err(HttpError::InvalidContentLength),
                "value={v:?}"
            );
        }
    }

    #[test]
    fn conflicting_content_length() {
        let raw = b"POST / HTTP/1.1\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\nhello!";
        assert_eq!(
            parse_request(raw, &lim()),
            Err(HttpError::InvalidContentLength)
        );
        // Duplicate but identical values are accepted.
        let ok = b"POST / HTTP/1.1\r\nContent-Length: 5\r\ncontent-length: 5\r\n\r\nhello";
        assert_eq!(parse_request(ok, &lim()).unwrap().body, b"hello");
    }

    #[test]
    fn truncated_body_is_rejected() {
        let raw = b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\nhello";
        assert_eq!(
            parse_request(raw, &lim()),
            Err(HttpError::InvalidContentLength)
        );
    }

    #[test]
    fn oversized_body_is_rejected() {
        let raw = b"POST / HTTP/1.1\r\nContent-Length: 1000000\r\n\r\n";
        let limits = HttpLimits {
            max_body_bytes: 1024,
            ..lim()
        };
        assert_eq!(parse_request(raw, &limits), Err(HttpError::BodyTooLarge));
        // Zero body is never oversized.
        let raw0 = b"POST / HTTP/1.1\r\nContent-Length: 0\r\n\r\n";
        assert!(parse_request(raw0, &limits).unwrap().body.is_empty());
    }

    #[test]
    fn chunked_transfer_encoding_rejected() {
        let raw = b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n";
        let err = parse_request(raw, &lim()).unwrap_err();
        assert_eq!(err, HttpError::UnsupportedTransferEncoding);
        assert!(err.to_string().to_lowercase().contains("chunked"));
        // Case/whitespace variants and mixed encodings are also rejected.
        let raw2 = b"POST / HTTP/1.1\r\ntransfer-encoding: gzip, Chunked\r\nContent-Length: 0\r\n\r\n";
        assert_eq!(
            parse_request(raw2, &lim()),
            Err(HttpError::UnsupportedTransferEncoding)
        );
    }

    #[test]
    fn method_parse_known_and_other() {
        assert_eq!(Method::parse("GET").unwrap(), Method::Get);
        assert_eq!(Method::parse("HEAD").unwrap(), Method::Head);
        assert_eq!(Method::parse("POST").unwrap(), Method::Post);
        assert_eq!(Method::parse("PUT").unwrap(), Method::Put);
        assert_eq!(Method::parse("DELETE").unwrap(), Method::Delete);
        assert_eq!(Method::parse("OPTIONS").unwrap(), Method::Options);
        assert_eq!(
            Method::parse("PROPFIND").unwrap(),
            Method::Other("PROPFIND".to_owned())
        );
        for bad in ["", "G ET", "GET/", "GE\0T", "GET\r\nX: y", "averyveryveryveryveryveryveryverylongmethod"] {
            assert_eq!(Method::parse(bad), Err(HttpError::InvalidMethod), "bad={bad:?}");
        }
    }

    #[test]
    fn response_parse_with_status_and_body() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\n\r\nhello";
        let res = parse_response(raw, &lim()).unwrap();
        assert_eq!(res.status, 200);
        assert_eq!(res.reason, "OK");
        assert_eq!(res.body, b"hello");
        assert_eq!(res.header("content-type"), Some("text/plain"));

        let raw404 = b"HTTP/1.0 404 Not Found\r\n\r\n";
        let res2 = parse_response(raw404, &lim()).unwrap();
        assert_eq!(res2.status, 404);
        assert_eq!(res2.reason, "Not Found");
        assert!(res2.body.is_empty());

        let raw_empty_reason = b"HTTP/1.1 204 \r\n\r\n";
        let res3 = parse_response(raw_empty_reason, &lim()).unwrap();
        assert_eq!(res3.status, 204);
        assert_eq!(res3.reason, "");
    }

    #[test]
    fn response_invalid_status() {
        for raw in [
            &b"HTTP/1.1 99 Low\r\n\r\n"[..],
            &b"HTTP/1.1 600 High\r\n\r\n"[..],
            &b"HTTP/1.1 20 OK\r\n\r\n"[..],
            &b"HTTP/1.1 2000 OK\r\n\r\n"[..],
            &b"HTTP/1.1 abc Bad\r\n\r\n"[..],
            &b"HTTP/1.1 200OK\r\n\r\n"[..],
        ] {
            assert!(parse_response(raw, &lim()).is_err(), "raw={raw:?}");
        }
        assert_eq!(
            parse_response(b"HTTP/9.9 200 OK\r\n\r\n", &lim()),
            Err(HttpError::InvalidVersion)
        );
        assert_eq!(
            parse_response(b"HTTP/1.1 099 Low\r\n\r\n", &lim()),
            Err(HttpError::InvalidStatus)
        );
    }

    #[test]
    fn reason_phrase_rejects_control_characters() {
        for raw in [
            &b"HTTP/1.1 200 O\x01K\r\n\r\n"[..],
            &b"HTTP/1.1 200 O\x7fK\r\n\r\n"[..],
            &b"HTTP/1.1 200 O\x0bK\r\n\r\n"[..],
        ] {
            assert!(
                matches!(parse_response(raw, &lim()), Err(HttpError::InvalidHeaderValue)),
                "raw={raw:?}"
            );
        }
        assert_eq!(parse_response(b"HTTP/1.1 200 O\tK\r\n\r\n", &lim()).unwrap().reason, "O\tK");
    }

    #[test]
    fn response_enforces_limits_and_chunked() {
        let limits = HttpLimits {
            max_body_bytes: 3,
            ..lim()
        };
        assert_eq!(
            parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nbody", &limits),
            Err(HttpError::BodyTooLarge)
        );
        assert_eq!(
            parse_response(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
                &lim()
            ),
            Err(HttpError::UnsupportedTransferEncoding)
        );
        assert_eq!(
            parse_response(b"HTTP/1.1 200 OK\r\nX: y\r\n", &lim()),
            Err(HttpError::MissingHeaderTerminator)
        );
    }

    #[test]
    fn header_map_case_insensitive_get() {
        let mut map = HeaderMap::new();
        map.insert("Content-Type", "text/html").unwrap();
        map.insert("X-Test", "one").unwrap();
        map.insert("x-test", " two ").unwrap();
        assert_eq!(map.get("CONTENT-TYPE"), Some("text/html"));
        assert_eq!(map.get("content-type"), Some("text/html"));
        assert_eq!(map.get("x-test"), Some("one"));
        assert_eq!(map.get_all("X-TEST"), vec!["one", "two"]);
        assert_eq!(map.get("missing"), None);
        assert_eq!(map.len(), 3);
        assert!(map.insert("Bad Name", "v").is_err());
        assert!(map.insert("X", "a\r\nb").is_err());
        assert!(map.is_empty() == false);
    }

    #[test]
    fn url_http_https_default_ports() {
        let u = parse_url("http://example.com").unwrap();
        assert_eq!(u.scheme, "http");
        assert_eq!(u.host, "example.com");
        assert_eq!(u.port, 80);
        assert_eq!(u.path, "/");
        assert_eq!(u.query, None);
        assert_eq!(u.to_string(), "http://example.com/");

        let s = parse_url("HTTPS://Example.COM/index.html?q=1").unwrap();
        assert_eq!(s.scheme, "https");
        assert_eq!(s.host, "example.com");
        assert_eq!(s.port, 443);
        assert_eq!(s.path, "/index.html");
        assert_eq!(s.query.as_deref(), Some("q=1"));
        assert_eq!(s.to_string(), "https://example.com/index.html?q=1");
    }

    #[test]
    fn url_custom_port() {
        let u = parse_url("http://example.com:8080/api/v1?x=1&y=2").unwrap();
        assert_eq!(u.port, 8080);
        assert_eq!(u.path, "/api/v1");
        assert_eq!(u.query.as_deref(), Some("x=1&y=2"));
        assert_eq!(u.to_string(), "http://example.com:8080/api/v1?x=1&y=2");

        let s = parse_url("https://example.com:8443").unwrap();
        assert_eq!(s.port, 8443);
        assert_eq!(s.to_string(), "https://example.com:8443/");
    }

    #[test]
    fn url_explicit_default_port_normalized() {
        let u = parse_url("http://example.com:80/a").unwrap();
        assert_eq!(u.port, 80);
        assert_eq!(u.to_string(), "http://example.com/a");
        let s = parse_url("https://example.com:443/a").unwrap();
        assert_eq!(s.port, 443);
        assert_eq!(s.to_string(), "https://example.com/a");

        // Canonical round-trip preserves the parsed value.
        let again = parse_url(&u.to_string()).unwrap();
        assert_eq!(again, u);
    }

    #[test]
    fn url_ipv6_bracketed() {
        let u = parse_url("http://[::1]:8080/status").unwrap();
        assert_eq!(u.scheme, "http");
        assert_eq!(u.host, "::1");
        assert_eq!(u.port, 8080);
        assert_eq!(u.path, "/status");
        assert_eq!(u.to_string(), "http://[::1]:8080/status");
        assert_eq!(parse_url(&u.to_string()).unwrap(), u);

        let d = parse_url("https://[2001:DB8::1]").unwrap();
        assert_eq!(d.host, "2001:db8::1");
        assert_eq!(d.port, 443);
        assert_eq!(d.to_string(), "https://[2001:db8::1]/");
        assert_eq!(parse_url(&d.to_string()).unwrap(), d);
    }

    #[test]
    fn url_ipv6_validation_rejects_malformed_literals() {
        for bad in [
            "http://[::::]/",
            "http://[:::]/",
            "http://[::1::2]/",
            "http://[1:2:3:4:5:6:7]/",
            "http://[1:2:3:4:5:6:7:8:9]/",
            "http://[1:2:3:4:5:6:7:8::]/",
            "http://[::1:2:3:4:5:6:7:8]/",
            "http://[1.2.3.4]/",
            "http://[::1.2.3]/",
            "http://[::ffff:999.1.1.1]/",
            "http://[::ffff:1.2.3.4.5]/",
            "http://[12345::]/",
            "http://[:1::2]/",
            "http://[::1:]/",
        ] {
            assert_eq!(parse_url(bad), Err(HttpError::InvalidUrl), "bad={bad:?}");
        }
        for good in [
            "http://[::]/",
            "http://[::1]/",
            "http://[2001:db8::1]/",
            "http://[1:2:3:4:5:6:7:8]/",
            "http://[::ffff:192.0.2.128]/",
            "http://[1:2:3:4:5:6:192.0.2.1]/",
        ] {
            let parsed = parse_url(good).unwrap_or_else(|e| panic!("good={good:?} err={e:?}"));
            assert_eq!(parse_url(&parsed.to_string()).unwrap(), parsed, "good={good:?}");
        }
    }

    #[test]
    fn url_unsupported_scheme() {
        assert_eq!(
            parse_url("ftp://example.com/file"),
            Err(HttpError::UnsupportedScheme)
        );
        assert_eq!(
            parse_url("file:///etc/passwd"),
            Err(HttpError::UnsupportedScheme)
        );
        assert_eq!(
            parse_url("javascript:alert(1)"),
            Err(HttpError::UnsupportedScheme)
        );
        assert_eq!(parse_url("example.com/path"), Err(HttpError::InvalidUrl));
        assert_eq!(parse_url("://example.com"), Err(HttpError::InvalidUrl));
    }

    #[test]
    fn url_missing_host_and_bad_authority() {
        for bad in [
            "http://",
            "http:///path",
            "http://?q=1",
            "https://:8080/",
            "http://[::1",
            "http://[]/",
            "http://[::1]x/",
            "http://a@example.com/",
            "http://user:pass@example.com/",
            "http://exa mple.com/",
            "http://exa_mple.com/",
            "http://-bad.com/",
            "http://bad-.com/",
            "http://a..b/",
            "http://example.com:80:90/",
            "http://::1/",
        ] {
            assert_eq!(parse_url(bad), Err(HttpError::InvalidUrl), "bad={bad:?}");
        }
    }

    #[test]
    fn url_bad_port() {
        for bad in [
            "http://example.com:0/",
            "http://example.com:65536/",
            "http://example.com:999999999999999999999/",
            "http://example.com:abc/",
            "http://example.com:-1/",
            "http://example.com:+80/",
            "http://example.com:/",
            "http://example.com:80x/",
        ] {
            assert_eq!(parse_url(bad), Err(HttpError::InvalidUrl), "bad={bad:?}");
        }
        assert_eq!(parse_url("http://example.com:65535/").unwrap().port, 65535);
        assert_eq!(parse_url("http://example.com:1/").unwrap().port, 1);
    }

    #[test]
    fn url_control_and_whitespace_rejected() {
        for bad in [
            "http://example.com/a b",
            " http://example.com/",
            "http://example.com/ ",
            "http://example.com/\x00",
            "http://example.com/\n",
            "http://example.com/\r\nX: y",
            "http://example.com/\x1f",
            "http://example.com/\x7f",
            "http://exam\tple.com/",
        ] {
            assert_eq!(parse_url(bad), Err(HttpError::InvalidUrl), "bad={bad:?}");
        }
    }

    #[test]
    fn url_length_limit() {
        let mut long = String::from("http://example.com/");
        while long.len() <= MAX_URL_LEN {
            long.push('a');
        }
        assert_eq!(parse_url(&long), Err(HttpError::InvalidUrl));
        let mut ok = String::from("http://example.com/");
        ok.push_str(&"a".repeat(MAX_URL_LEN - ok.len()));
        assert_eq!(ok.len(), MAX_URL_LEN);
        assert!(parse_url(&ok).is_ok());
    }

    #[test]
    fn url_path_query_fragment_edge_cases() {
        let u = parse_url("http://example.com?x=1").unwrap();
        assert_eq!(u.path, "/");
        assert_eq!(u.query.as_deref(), Some("x=1"));
        assert_eq!(u.to_string(), "http://example.com/?x=1");

        let f = parse_url("http://example.com/a?b=c#frag").unwrap();
        assert_eq!(f.path, "/a");
        assert_eq!(f.query.as_deref(), Some("b=c"));
        assert_eq!(f.to_string(), "http://example.com/a?b=c");

        let q = parse_url("http://example.com/a?").unwrap();
        assert_eq!(q.query.as_deref(), Some(""));
        assert_eq!(q.to_string(), "http://example.com/a?");
        assert_eq!(parse_url(&q.to_string()).unwrap(), q);

        let ip = parse_url("http://127.0.0.1:3000/health").unwrap();
        assert_eq!(ip.host, "127.0.0.1");
        assert_eq!(ip.port, 3000);
        assert_eq!(ip.to_string(), "http://127.0.0.1:3000/health");
    }

    #[test]
    fn url_canonical_roundtrip_matrix() {
        for input in [
            "http://example.com",
            "http://example.com/",
            "https://sub.example.com:8443/a/b/c?x=1&y=2",
            "http://127.0.0.1:8080/",
            "http://[::1]:9000/x?y=z",
            "HTTPS://Example.COM:443/Path?Query=Value",
            "http://example.com/a/b?empty=",
        ] {
            let parsed = parse_url(input).unwrap();
            let canonical = parsed.to_string();
            let reparsed = parse_url(&canonical).unwrap();
            assert_eq!(reparsed, parsed, "input={input}");
            assert_eq!(reparsed.to_string(), canonical, "input={input}");
        }
    }

    #[test]
    fn errors_display_nonempty() {
        let all = [
            HttpError::InvalidMethod,
            HttpError::InvalidVersion,
            HttpError::InvalidStatus,
            HttpError::MissingHeaderTerminator,
            HttpError::HeaderTooLarge,
            HttpError::TooManyHeaders,
            HttpError::InvalidHeaderName,
            HttpError::InvalidHeaderValue,
            HttpError::InvalidContentLength,
            HttpError::BodyTooLarge,
            HttpError::InvalidUrl,
            HttpError::UnsupportedScheme,
            HttpError::UnsupportedTransferEncoding,
        ];
        for e in all {
            assert!(!e.to_string().is_empty());
        }
    }

    #[test]
    fn arbitrary_garbage_never_panics() {
        let inputs: &[&[u8]] = &[
            b"",
            b"\r\n\r\n",
            b"\0\0\0\0\r\n\r\n",
            b"\xff\xfe\r\n\r\n",
            b"GET / HTTP/1.1\r\n\xff\xff: x\r\n\r\n",
            b"GET / HTTP/1.1\r\nX: \xff\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n\xff",
            b"HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551616\r\n\r\n",
            b"POST / HTTP/1.1\r\nContent-Length: 18446744073709551616\r\n\r\n",
            b"GET /\xff HTTP/1.1\r\n\r\n",
        ];
        for raw in inputs {
            let _ = parse_request(raw, &lim());
            let _ = parse_response(raw, &lim());
        }
        let urls = [
            "",
            ":",
            "://",
            "http://",
            "http://[",
            "http://[]",
            "http://[::1]:",
            "http://[::1]:0",
            "http://a.b.c:65536/",
            "https://\u{00e9}.com/",
            "http://example.com/\u{00e9}",
            "http://example.com:0000000000000000000080/",
        ];
        for u in urls {
            let _ = parse_url(u);
        }
    }
}
