//! Plain HTTP/1.1 client for `alphex-browser-cli`: input classification,
//! request building, bounded response parsing, chunked decoding, and
//! redirect following.
//!
//! This module deliberately contains no TLS: `https://` URLs are rejected
//! with a clear error before any socket is opened. All request/response
//! parsing lives in pure, unit-testable functions; the socket path
//! (`fetch_once`/`read_response`) reuses the same parsers.
//!
//! Framing support (RFC 9112 subset): `Content-Length`,
//! `Transfer-Encoding: chunked`, and connection-close bodies. Responses
//! with a bodyless status (1xx, 204, 304) never carry a body regardless of
//! headers. Header names are matched ASCII case-insensitively.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use alphex_http::parse_url;
pub use alphex_http::Url;

use crate::cli::{CliError, MAX_REDIRECTS, USER_AGENT};

/// Maximum accepted header-section size (status line + headers), in bytes.
pub const MAX_HEADER_BYTES: usize = 64 * 1024;
/// Maximum number of header fields accepted in one response head.
pub const MAX_HEADERS: usize = 128;
/// Maximum accepted length of one chunk-size or trailer line.
pub const MAX_CHUNK_LINE: usize = 1024;

/// Hard cap on raw bytes buffered while decoding a chunked body: the
/// decoded body is capped by `max_bytes`, and this guards against chunk
/// framing whose overhead (extensions, tiny chunks) vastly exceeds the
/// payload size.
pub fn chunked_raw_cap(max_bytes: usize) -> usize {
    max_bytes.saturating_mul(8).saturating_add(MAX_HEADER_BYTES)
}

/// Where the HTML input comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputSource {
    /// Read the document from stdin.
    Stdin,
    /// Read the document from a local file.
    LocalFile(PathBuf),
    /// Fetch the document over plain HTTP.
    Http(Url),
}

/// Classify the `<input>` CLI argument: `-` is stdin, `http(s)://` is
/// remote (with `https://` rejected), anything else is a local file path.
pub fn classify_input(spec: &str) -> Result<InputSource, CliError> {
    if spec == "-" {
        return Ok(InputSource::Stdin);
    }
    let lower = spec.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let url = parse_url(spec).map_err(|e| CliError::InvalidUrl(format!("`{spec}`: {e}")))?;
        if url.scheme == "https" {
            return Err(CliError::HttpsUnsupported(format!(
                "`{spec}`: HTTPS is not supported (no TLS); use an http:// URL or a local file"
            )));
        }
        return Ok(InputSource::Http(url));
    }
    if lower.contains("://") {
        return Err(CliError::InvalidUrl(format!(
            "`{spec}`: only http:// URLs are fetched; pass a local file path otherwise"
        )));
    }
    Ok(InputSource::LocalFile(PathBuf::from(spec)))
}

/// Tunable limits for one fetch (all redirect hops included).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchOptions {
    /// Maximum decoded body size per response, in bytes.
    pub max_bytes: usize,
    /// Maximum number of redirects to follow.
    pub max_redirects: usize,
    /// Per-attempt TCP connect timeout.
    pub connect_timeout: Duration,
    /// Per-read socket timeout.
    pub read_timeout: Duration,
    /// Overall deadline for the whole fetch (all hops).
    pub total_timeout: Duration,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            max_bytes: crate::cli::DEFAULT_MAX_BYTES,
            max_redirects: MAX_REDIRECTS,
            connect_timeout: Duration::from_secs(5),
            read_timeout: Duration::from_secs(5),
            total_timeout: Duration::from_secs(30),
        }
    }
}

impl FetchOptions {
    /// Default timeouts and redirect limit with a custom body cap.
    pub fn with_max_bytes(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            ..Self::default()
        }
    }
}

/// Result of a successful fetch after following redirects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchResult {
    /// Final HTTP status code (2xx).
    pub status: u16,
    /// The URL whose response was returned (after redirects).
    pub final_url: Url,
    /// Number of redirects followed.
    pub redirects: usize,
    /// Sum of body bytes fetched across all requests (redirects included).
    pub fetched_bytes: usize,
    /// The final response body.
    pub body: Vec<u8>,
}

/// Authority string for the `Host` header: brackets for IPv6 literals, and
/// the port only when it is not the scheme default.
pub fn host_header_value(url: &Url) -> String {
    let host = url.host_for_authority();
    if url.is_default_port() {
        host
    } else {
        format!("{host}:{}", url.port)
    }
}

/// Request-target for the request line: path plus query when present.
pub fn request_target(url: &Url) -> String {
    match &url.query {
        Some(q) => format!("{}?{}", url.path, q),
        None => url.path.clone(),
    }
}

/// Build the exact GET request bytes sent for `url`.
pub fn build_request(url: &Url) -> Vec<u8> {
    format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {}\r\nAccept: text/html\r\nConnection: close\r\n\r\n",
        request_target(url),
        host_header_value(url),
        USER_AGENT,
    )
    .into_bytes()
}

/// Fetch `url` over plain HTTP/1.1, following up to
/// `opts.max_redirects` redirects (301/302/303/307/308).
///
/// Returns an error for non-2xx final status, malformed or oversized
/// responses, timeouts, and connection failures — never panics.
pub fn fetch(url: &Url, opts: &FetchOptions) -> Result<FetchResult, CliError> {
    // Defense in depth for every hop: this client speaks plain HTTP only.
    if url.scheme != "http" {
        return Err(CliError::HttpsUnsupported(format!(
            "`{url}`: only http:// URLs are supported (no TLS)"
        )));
    }
    let deadline = Instant::now()
        .checked_add(opts.total_timeout)
        .ok_or_else(|| CliError::Timeout("fetch deadline overflowed".to_string()))?;
    let mut current = url.clone();
    let mut redirects = 0usize;
    let mut fetched_bytes = 0usize;

    loop {
        let (head, body) = fetch_once(&current, opts, deadline)?;
        fetched_bytes = fetched_bytes.saturating_add(body.len());

        if is_redirect_status(head.status) {
            let location = match head.header("location") {
                Some(loc) => loc.to_string(),
                None => {
                    return Err(CliError::MalformedResponse(format!(
                        "status {} redirect without a Location header",
                        head.status
                    )));
                }
            };
            let next = resolve_location(&current, &location)?;
            redirects += 1;
            if redirects > opts.max_redirects {
                return Err(CliError::TooManyRedirects {
                    limit: opts.max_redirects,
                    url: next.to_string(),
                });
            }
            current = next;
            continue;
        }

        if !(200..300).contains(&head.status) {
            return Err(CliError::NonSuccess {
                status: head.status,
                reason: head.reason.clone(),
                url: current.to_string(),
            });
        }

        return Ok(FetchResult {
            status: head.status,
            final_url: current,
            redirects,
            fetched_bytes,
            body,
        });
    }
}

/// Whether `status` is a redirect this client follows.
pub fn is_redirect_status(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// One request/response exchange over a fresh TCP connection.
fn fetch_once(
    url: &Url,
    opts: &FetchOptions,
    deadline: Instant,
) -> Result<(ResponseHead, Vec<u8>), CliError> {
    let authority = host_header_value(url);

    // Resolve and connect.
    let addrs: Vec<std::net::SocketAddr> = (url.host.as_str(), url.port)
        .to_socket_addrs()
        .map_err(|e| {
            CliError::ConnectionFailed(format!("cannot resolve `{authority}`: {e}"))
        })?
        .collect();
    if addrs.is_empty() {
        return Err(CliError::ConnectionFailed(format!(
            "`{authority}` resolved to no addresses"
        )));
    }

    let mut last_err = String::new();
    let mut stream: Option<TcpStream> = None;
    for addr in &addrs {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(CliError::Timeout(format!(
                "timed out before connecting to `{authority}`"
            )));
        }
        let timeout = remaining.min(opts.connect_timeout);
        match TcpStream::connect_timeout(addr, timeout) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last_err = format!("{addr}: {e}"),
        }
    }
    let mut stream = match stream {
        Some(s) => s,
        None => {
            return Err(CliError::ConnectionFailed(format!(
                "could not connect to `{authority}`: {last_err}"
            )));
        }
    };

    // Send the request.
    let request = build_request(url);
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(CliError::Timeout(format!(
            "timed out before sending request to `{authority}`"
        )));
    }
    stream
        .set_write_timeout(Some(remaining.min(opts.read_timeout)))
        .map_err(|e| CliError::Io {
            context: "setting socket write timeout".to_string(),
            message: e.to_string(),
        })?;
    stream.write_all(&request).map_err(|e| CliError::Io {
        context: format!("sending request to `{authority}`"),
        message: e.to_string(),
    })?;

    read_response(&mut stream, opts, deadline)
}

/// How a response body is framed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyFraming {
    /// Exactly `n` body bytes.
    ContentLength(usize),
    /// Chunked transfer coding.
    Chunked,
    /// Read until the connection closes.
    UntilClose,
    /// The status never carries a body (1xx, 204, 304).
    Empty,
}

/// Parsed status line and header fields of one response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseHead {
    /// Status code (100..=599).
    pub status: u16,
    /// Reason phrase (may be empty).
    pub reason: String,
    /// Header fields with lowercase names and trimmed values.
    pub headers: Vec<(String, String)>,
}

impl ResponseHead {
    /// First value for `name`, matched ASCII case-insensitively.
    pub fn header(&self, name: &str) -> Option<&str> {
        header_value(&self.headers, name)
    }
}

/// First value for `name` in `headers`, matched ASCII case-insensitively.
pub fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let needle = name.to_ascii_lowercase();
    headers
        .iter()
        .find(|(n, _)| *n == needle)
        .map(|(_, v)| v.as_str())
}

/// Find the `\r\n\r\n` header terminator starting at byte `from`; returns
/// the absolute index where the header section ends (terminator start).
pub fn find_header_end(bytes: &[u8], from: usize) -> Option<usize> {
    let hay = bytes.get(from..)?;
    let rel = hay.windows(4).position(|w| w == b"\r\n\r\n")?;
    Some(from + rel)
}

/// Parse one response head section (status line + headers, without the
/// terminating CRLFCRLF). Header names are lowercased and matched
/// case-insensitively; obsolete header folding is rejected.
pub fn parse_head(head: &[u8]) -> Result<ResponseHead, CliError> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let (status, reason) = parse_status_line(status_line)?;

    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err(CliError::MalformedResponse(
                "obsolete header folding is not supported".to_string(),
            ));
        }
        let Some((raw_name, raw_value)) = line.split_once(':') else {
            return Err(CliError::MalformedResponse(format!(
                "malformed header line: `{line}`"
            )));
        };
        let name = raw_name.trim().to_ascii_lowercase();
        if name.is_empty() || !name.bytes().all(is_tchar) {
            return Err(CliError::MalformedResponse(format!(
                "invalid header name in line: `{line}`"
            )));
        }
        headers.push((name, raw_value.trim().to_string()));
        if headers.len() > MAX_HEADERS {
            return Err(CliError::TooLarge(format!(
                "more than {MAX_HEADERS} response header fields"
            )));
        }
    }

    Ok(ResponseHead {
        status,
        reason,
        headers,
    })
}

/// Parse `HTTP/1.x SP ddd [SP reason]`.
fn parse_status_line(line: &str) -> Result<(u16, String), CliError> {
    let mut parts = line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    let valid_version =
        version.len() == 8 && version.starts_with("HTTP/1.") && version.as_bytes()[7].is_ascii_digit();
    if !valid_version {
        return Err(CliError::MalformedResponse(format!(
            "invalid status line `{line}`"
        )));
    }
    let code = match parts.next() {
        Some(c) => c,
        None => {
            return Err(CliError::MalformedResponse(format!(
                "status line `{line}` has no status code"
            )));
        }
    };
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CliError::MalformedResponse(format!(
            "invalid status code in line `{line}`"
        )));
    }
    let status = code
        .parse::<u16>()
        .map_err(|_| CliError::MalformedResponse(format!("invalid status code `{code}`")))?;
    if !(100..=599).contains(&status) {
        return Err(CliError::MalformedResponse(format!(
            "status code {status} is out of range"
        )));
    }
    let reason = parts.next().unwrap_or("").trim().to_string();
    Ok((status, reason))
}

/// RFC 9110 `tchar` predicate (valid HTTP header-name byte).
fn is_tchar(b: u8) -> bool {
    matches!(
        b,
        b'!' | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'\''
            | b'*'
            | b'+'
            | b'-'
            | b'.'
            | b'^'
            | b'_'
            | b'`'
            | b'|'
            | b'~'
            | b'0'..=b'9'
            | b'A'..=b'Z'
            | b'a'..=b'z'
    )
}

/// Determine the body framing of a response from its status and headers,
/// enforcing the `max_bytes` cap on declared sizes.
pub fn classify_framing(
    status: u16,
    headers: &[(String, String)],
    max_bytes: usize,
) -> Result<BodyFraming, CliError> {
    // 1xx, 204, and 304 responses never carry a body, whatever the headers say.
    if (100..200).contains(&status) || status == 204 || status == 304 {
        return Ok(BodyFraming::Empty);
    }

    if let Some(te) = header_value(headers, "transfer-encoding") {
        let lower = te.to_ascii_lowercase();
        let parts: Vec<&str> = lower.split(',').map(str::trim).collect();
        if parts.len() == 1 && parts[0] == "chunked" {
            return Ok(BodyFraming::Chunked);
        }
        return Err(CliError::MalformedResponse(format!(
            "unsupported Transfer-Encoding `{te}` (only `chunked` is supported)"
        )));
    }

    let mut declared: Option<u64> = None;
    for (_, value) in headers.iter().filter(|(n, _)| n == "content-length") {
        let raw = value.trim();
        let parsed = if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
            None
        } else {
            raw.parse::<u64>().ok()
        };
        let n = match parsed {
            Some(n) => n,
            None => {
                return Err(CliError::MalformedResponse(format!(
                    "invalid Content-Length `{value}`"
                )));
            }
        };
        match declared {
            Some(prev) if prev != n => {
                return Err(CliError::MalformedResponse(format!(
                    "conflicting Content-Length values `{prev}` and `{n}`"
                )));
            }
            _ => declared = Some(n),
        }
    }

    match declared {
        Some(n) => {
            if n > max_bytes as u64 {
                return Err(CliError::TooLarge(format!(
                    "declared Content-Length {n} exceeds the --max-bytes cap ({max_bytes} bytes)"
                )));
            }
            Ok(BodyFraming::ContentLength(n as usize))
        }
        None => Ok(BodyFraming::UntilClose),
    }
}

/// A fully parsed response: head, framing, and body.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedResponse {
    pub head: ResponseHead,
    pub framing: BodyFraming,
    pub body: Vec<u8>,
}

/// Outcome of parsing a (possibly partial) response byte buffer.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResponseParse {
    /// A complete response with its (possibly empty) body.
    Complete(ParsedResponse),
    /// The bytes so far are valid but incomplete; read more.
    NeedMore,
}

/// Parse a complete or partial HTTP response from `bytes`, enforcing
/// `max_bytes` on the decoded body. This is the pure parsing core used by
/// both the unit tests and (piecewise) the socket path.
#[cfg(test)]
pub fn parse_http_response(bytes: &[u8], max_bytes: usize) -> Result<ResponseParse, CliError> {
    let term = match find_header_end(bytes, 0) {
        Some(t) => t,
        None => {
            if bytes.len() > MAX_HEADER_BYTES {
                return Err(CliError::TooLarge(format!(
                    "response header section exceeds {MAX_HEADER_BYTES} bytes"
                )));
            }
            return Ok(ResponseParse::NeedMore);
        }
    };
    if term > MAX_HEADER_BYTES {
        return Err(CliError::TooLarge(format!(
            "response header section exceeds {MAX_HEADER_BYTES} bytes"
        )));
    }
    let head = parse_head(&bytes[..term])?;
    let framing = classify_framing(head.status, &head.headers, max_bytes)?;
    let body_bytes = &bytes[term + 4..];

    match framing {
        BodyFraming::Empty => Ok(ResponseParse::Complete(ParsedResponse {
            head,
            framing,
            body: Vec::new(),
        })),
        BodyFraming::ContentLength(n) => {
            if body_bytes.len() < n {
                return Ok(ResponseParse::NeedMore);
            }
            Ok(ResponseParse::Complete(ParsedResponse {
                head,
                framing,
                body: body_bytes[..n].to_vec(),
            }))
        }
        BodyFraming::Chunked => match decode_chunked(body_bytes, max_bytes)? {
            DecodeOutcome::Complete { body, .. } => Ok(ResponseParse::Complete(ParsedResponse {
                head,
                framing,
                body,
            })),
            DecodeOutcome::Incomplete => Ok(ResponseParse::NeedMore),
        },
        BodyFraming::UntilClose => {
            if body_bytes.len() > max_bytes {
                return Err(CliError::TooLarge(format!(
                    "response body exceeds the --max-bytes cap ({max_bytes} bytes)"
                )));
            }
            Ok(ResponseParse::Complete(ParsedResponse {
                head,
                framing,
                body: body_bytes.to_vec(),
            }))
        }
    }
}

/// Outcome of decoding a chunked byte stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeOutcome {
    /// Decoded body plus how many input bytes the chunked coding consumed
    /// (final `0` chunk and trailers included).
    Complete {
        body: Vec<u8>,
        consumed: usize,
    },
    /// The input is a valid prefix of a chunked body but ends mid-stream.
    Incomplete,
}

/// Decode a (possibly partial) chunked transfer coding from `input`,
/// enforcing `max_bytes` on the decoded size. Accepts `CRLF` and tolerates
/// bare `LF` line endings; chunk extensions and trailers are skipped.
pub fn decode_chunked(input: &[u8], max_bytes: usize) -> Result<DecodeOutcome, CliError> {
    let mut body: Vec<u8> = Vec::new();
    let mut pos = 0usize;

    loop {
        // Chunk-size line: hex size [; extensions].
        let (line_end, line) = match read_line(input, pos, MAX_CHUNK_LINE)? {
            Some(found) => found,
            None => return Ok(DecodeOutcome::Incomplete),
        };
        let size_str = line.split(';').next().unwrap_or("");
        if size_str.is_empty() || !size_str.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(CliError::MalformedResponse(format!(
                "invalid chunk size `{line}`"
            )));
        }
        let size = u64::from_str_radix(size_str, 16).map_err(|_| {
            CliError::MalformedResponse(format!("chunk size `{size_str}` overflows"))
        })?;
        pos = line_end;

        if size == 0 {
            // Final chunk: skip trailers until an empty line.
            loop {
                let (trailer_end, trailer) = match read_line(input, pos, MAX_CHUNK_LINE)? {
                    Some(found) => found,
                    None => return Ok(DecodeOutcome::Incomplete),
                };
                pos = trailer_end;
                if trailer.is_empty() {
                    return Ok(DecodeOutcome::Complete {
                        body,
                        consumed: pos,
                    });
                }
            }
        }

        let size = match usize::try_from(size) {
            Ok(s) => s,
            Err(_) => {
                return Err(CliError::MalformedResponse(
                    "chunk size exceeds addressable size".to_string(),
                ));
            }
        };
        if body.len().saturating_add(size) > max_bytes {
            return Err(CliError::TooLarge(format!(
                "chunked body exceeds the --max-bytes cap ({max_bytes} bytes)"
            )));
        }
        let data_end = match pos.checked_add(size) {
            Some(end) => end,
            None => {
                return Err(CliError::MalformedResponse(
                    "chunk size exceeds addressable size".to_string(),
                ));
            }
        };
        if data_end > input.len() {
            return Ok(DecodeOutcome::Incomplete);
        }
        body.extend_from_slice(&input[pos..data_end]);
        pos = data_end;

        // Line ending after the chunk data (CRLF, tolerating bare LF).
        match input.get(pos..) {
            None | Some([]) => return Ok(DecodeOutcome::Incomplete),
            Some(&[b'\n', ..]) => pos += 1,
            Some(&[b'\r', b'\n', ..]) => pos += 2,
            // A lone `\r` at the buffer end may be half of a CRLF that has
            // not arrived yet; only a real mismatch is malformed.
            Some(&[b'\r']) => return Ok(DecodeOutcome::Incomplete),
            Some(_) => {
                return Err(CliError::MalformedResponse(
                    "missing line ending after chunk data".to_string(),
                ));
            }
        }
    }
}

/// Read one line starting at `from` (terminated by `\n`, with an optional
/// preceding `\r`). Returns `(index_after_line, line_without_ending)` or
/// `None` when no complete line is buffered; errors when a line exceeds
/// `cap` bytes.
fn read_line<'a>(
    input: &'a [u8],
    from: usize,
    cap: usize,
) -> Result<Option<(usize, &'a str)>, CliError> {
    let hay = input.get(from..).unwrap_or(&[]);
    let found = match hay.iter().position(|&b| b == b'\n') {
        Some(rel) => rel,
        None => {
            if hay.len() > cap {
                return Err(CliError::TooLarge(format!(
                    "chunk or trailer line exceeds {cap} bytes"
                )));
            }
            return Ok(None);
        }
    };
    let mut line = &hay[..found];
    if line.last() == Some(&b'\r') {
        line = &line[..line.len() - 1];
    }
    if line.len() > cap {
        return Err(CliError::TooLarge(format!(
            "chunk or trailer line exceeds {cap} bytes"
        )));
    }
    let text = std::str::from_utf8(line).map_err(|_| {
        CliError::MalformedResponse("chunk or trailer line is not valid UTF-8".to_string())
    })?;
    Ok(Some((from + found + 1, text)))
}

/// Resolve a `Location` header value against `base` (RFC 3986 subset):
/// absolute http(s) URLs, scheme-relative `//host`, absolute paths, and
/// relative paths (with basic `.`/`..` removal). `https://` targets are
/// rejected with a clear error; everything is re-validated with
/// `alphex_http::parse_url`.
pub fn resolve_location(base: &Url, location: &str) -> Result<Url, CliError> {
    let loc = location.trim();
    if loc.is_empty() {
        return Err(CliError::InvalidRedirect(
            "redirect has an empty Location".to_string(),
        ));
    }

    // Absolute URL.
    let lower = loc.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let url = parse_url(loc)
            .map_err(|e| CliError::InvalidRedirect(format!("Location `{loc}`: {e}")))?;
        if url.scheme == "https" {
            return Err(CliError::HttpsUnsupported(format!(
                "redirect target `{loc}` uses HTTPS, which is not supported (no TLS)"
            )));
        }
        return Ok(url);
    }

    // Scheme-relative `//host[:port]/path`.
    if lower.starts_with("//") {
        let full = format!("http:{loc}");
        return parse_url(&full)
            .map_err(|e| CliError::InvalidRedirect(format!("Location `{loc}`: {e}")));
    }

    // Path (and optional query); fragments are dropped.
    let without_fragment = match loc.find('#') {
        Some(i) => &loc[..i],
        None => loc,
    };
    let (path_part, query_part) = match without_fragment.find('?') {
        Some(i) => (&without_fragment[..i], Some(&without_fragment[i + 1..])),
        None => (without_fragment, None),
    };

    let new_path = if path_part.is_empty() {
        base.path.clone()
    } else if path_part.starts_with('/') {
        normalize_dot_segments(path_part)
    } else {
        let dir_end = base.path.rfind('/').map(|i| i + 1).unwrap_or(0);
        let joined = format!("{}{}", &base.path[..dir_end], path_part);
        normalize_dot_segments(&joined)
    };

    let authority = host_header_value(base);
    let mut full = format!("http://{authority}{new_path}");
    if let Some(q) = query_part {
        full.push('?');
        full.push_str(q);
    }
    parse_url(&full).map_err(|e| CliError::InvalidRedirect(format!("Location `{loc}`: {e}")))
}

/// Remove `.` and `..` segments from an absolute path (RFC 3986 §5.2.4
/// subset). Input must start with `/`.
pub fn normalize_dot_segments(path: &str) -> String {
    let raw = path.strip_prefix('/').unwrap_or(path);
    let segments: Vec<&str> = raw.split('/').collect();
    let last = segments.len().saturating_sub(1);
    let mut out: Vec<&str> = Vec::with_capacity(segments.len());
    for (i, seg) in segments.iter().enumerate() {
        match *seg {
            "." => {
                if i == last {
                    out.push("");
                }
            }
            ".." => {
                out.pop();
                if i == last {
                    out.push("");
                }
            }
            s => out.push(s),
        }
    }
    let mut result = String::with_capacity(path.len() + 8);
    result.push('/');
    result.push_str(&out.join("/"));
    result
}

/// Read one buffered chunk (up to 8 KiB) from `stream` into `buf`, never
/// letting `buf` grow beyond `cap`. Returns `Ok(0)` on EOF.
fn read_more(
    stream: &mut TcpStream,
    buf: &mut Vec<u8>,
    cap: usize,
    opts: &FetchOptions,
    deadline: Instant,
) -> Result<usize, CliError> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(CliError::Timeout(
            "total response timeout exceeded".to_string(),
        ));
    }
    stream
        .set_read_timeout(Some(remaining.min(opts.read_timeout)))
        .map_err(|e| CliError::Io {
            context: "setting socket read timeout".to_string(),
            message: e.to_string(),
        })?;

    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(0),
            Ok(n) => {
                if buf.len() + n > cap {
                    return Err(CliError::TooLarge(format!(
                        "response exceeds read cap of {cap} bytes"
                    )));
                }
                buf.extend_from_slice(&chunk[..n]);
                return Ok(n);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock
                || e.kind() == io::ErrorKind::TimedOut =>
            {
                return Err(CliError::Timeout(
                    "timed out waiting for response data".to_string(),
                ));
            }
            Err(e) => {
                return Err(CliError::Io {
                    context: "reading HTTP response".to_string(),
                    message: e.to_string(),
                });
            }
        }
    }
}

/// Read one full response from `stream`: headers first (skipping at most
/// three informational 1xx responses), then the body per its framing.
fn read_response(
    stream: &mut TcpStream,
    opts: &FetchOptions,
    deadline: Instant,
) -> Result<(ResponseHead, Vec<u8>), CliError> {
    let mut buf: Vec<u8> = Vec::with_capacity(16 * 1024);
    // Room for up to 3 skipped informational heads plus the real one.
    let head_cap = MAX_HEADER_BYTES * 4;

    let mut scan = 0usize;
    let mut informational = 0usize;
    let (head, body_offset) = loop {
        // Read until a complete head section is buffered from `scan`.
        let term = loop {
            match find_header_end(&buf, scan) {
                Some(t) => break t,
                None => {
                    if buf.len() - scan > MAX_HEADER_BYTES {
                        return Err(CliError::TooLarge(format!(
                            "response header section exceeds {MAX_HEADER_BYTES} bytes"
                        )));
                    }
                    if read_more(stream, &mut buf, head_cap, opts, deadline)? == 0 {
                        return Err(CliError::TruncatedResponse(
                            "connection closed before response headers completed".to_string(),
                        ));
                    }
                }
            }
        };
        let parsed = parse_head(&buf[scan..term])?;
        if (100..200).contains(&parsed.status) {
            informational += 1;
            if informational > 3 {
                return Err(CliError::MalformedResponse(
                    "too many informational responses".to_string(),
                ));
            }
            scan = term + 4;
        } else {
            break (parsed, term + 4);
        }
    };

    let body = match classify_framing(head.status, &head.headers, opts.max_bytes)? {
        BodyFraming::Empty => Vec::new(),
        BodyFraming::ContentLength(n) => {
            let needed = match body_offset.checked_add(n) {
                Some(v) => v,
                None => {
                    return Err(CliError::MalformedResponse(
                        "Content-Length exceeds addressable size".to_string(),
                    ));
                }
            };
            while buf.len() < needed {
                if read_more(stream, &mut buf, needed + 8192, opts, deadline)? == 0 {
                    return Err(CliError::TruncatedResponse(
                        "connection closed before Content-Length body completed".to_string(),
                    ));
                }
            }
            buf[body_offset..needed].to_vec()
        }
        BodyFraming::Chunked => {
            let cap = body_offset + chunked_raw_cap(opts.max_bytes);
            loop {
                match decode_chunked(&buf[body_offset..], opts.max_bytes)? {
                    DecodeOutcome::Complete { body, .. } => break body,
                    DecodeOutcome::Incomplete => {
                        let n = match read_more(stream, &mut buf, cap, opts, deadline) {
                            Ok(n) => n,
                            Err(CliError::TooLarge(_)) => {
                                return Err(CliError::TooLarge(format!(
                                    "chunked framing overhead exceeds the --max-bytes cap ({} bytes)",
                                    opts.max_bytes
                                )));
                            }
                            Err(e) => return Err(e),
                        };
                        if n == 0 {
                            return Err(CliError::TruncatedResponse(
                                "connection closed before chunked body completed".to_string(),
                            ));
                        }
                    }
                }
            }
        }
        BodyFraming::UntilClose => {
            let cap = body_offset + opts.max_bytes + 1;
            loop {
                match read_more(stream, &mut buf, cap, opts, deadline) {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(CliError::TooLarge(_)) => {
                        return Err(CliError::TooLarge(format!(
                            "response body exceeds the --max-bytes cap ({} bytes)",
                            opts.max_bytes
                        )));
                    }
                    Err(e) => return Err(e),
                }
            }
            let body = &buf[body_offset..];
            if body.len() > opts.max_bytes {
                return Err(CliError::TooLarge(format!(
                    "response body exceeds the --max-bytes cap ({} bytes)",
                    opts.max_bytes
                )));
            }
            body.to_vec()
        }
    };

    Ok((head, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn test_fetch_opts(max_bytes: usize) -> FetchOptions {
        FetchOptions {
            max_bytes,
            max_redirects: MAX_REDIRECTS,
            connect_timeout: Duration::from_secs(2),
            read_timeout: Duration::from_secs(2),
            total_timeout: Duration::from_secs(10),
        }
    }

    fn assert_complete(bytes: &[u8], max_bytes: usize) -> ParsedResponse {
        match parse_http_response(bytes, max_bytes).expect("parse should succeed") {
            ResponseParse::Complete(parsed) => parsed,
            ResponseParse::NeedMore => panic!("expected complete response for {bytes:?}"),
        }
    }

    // --- Input classification -------------------------------------------------

    #[test]
    fn classify_input_variants() {
        assert_eq!(classify_input("-"), Ok(InputSource::Stdin));
        assert_eq!(
            classify_input("/tmp/page.html"),
            Ok(InputSource::LocalFile(PathBuf::from("/tmp/page.html")))
        );
        assert_eq!(
            classify_input("relative.html"),
            Ok(InputSource::LocalFile(PathBuf::from("relative.html")))
        );

        let http = classify_input("http://127.0.0.1:8080/x").expect("http url");
        assert!(matches!(http, InputSource::Http(_)));
        let upper = classify_input("HTTP://127.0.0.1:8080/x").expect("uppercase scheme url");
        assert!(matches!(upper, InputSource::Http(_)));

        assert!(matches!(
            classify_input("https://example.com/"),
            Err(CliError::HttpsUnsupported(_))
        ));
        assert!(matches!(
            classify_input("ftp://example.com/file"),
            Err(CliError::InvalidUrl(_))
        ));
        assert!(matches!(
            classify_input("notaurl://weird"),
            Err(CliError::InvalidUrl(_))
        ));
        // Empty input becomes a (failing) local file, not a panic.
        assert_eq!(
            classify_input(""),
            Ok(InputSource::LocalFile(PathBuf::from("")))
        );
    }

    // --- Request building -----------------------------------------------------

    #[test]
    fn build_request_exact_bytes() {
        let url = parse_url("http://example.com").expect("valid url");
        let req = build_request(&url);
        assert_eq!(
            req,
            b"GET / HTTP/1.1\r\nHost: example.com\r\nUser-Agent: AlphexBrowser/0.1\r\nAccept: text/html\r\nConnection: close\r\n\r\n"
        );
    }

    #[test]
    fn build_request_roundtrips_through_alphex_http() {
        use alphex_http::{parse_request, HttpLimits, Method};

        let url = parse_url("http://127.0.0.1:8080/a/b?x=1&y=2").expect("valid url");
        let req = build_request(&url);
        let parsed = parse_request(&req, &HttpLimits::default()).expect("request must parse");
        assert_eq!(parsed.method, Method::Get);
        assert_eq!(parsed.version, "HTTP/1.1");
        assert_eq!(parsed.target, "/a/b?x=1&y=2");
        assert_eq!(parsed.header("host"), Some("127.0.0.1:8080"));
        assert_eq!(parsed.header("user-agent"), Some(USER_AGENT));
        assert_eq!(parsed.header("accept"), Some("text/html"));
        assert_eq!(parsed.header("connection"), Some("close"));
        assert!(parsed.body.is_empty());

        // IPv6 authorities keep their brackets in the Host header.
        let v6 = parse_url("http://[::1]:9000/x").expect("valid ipv6 url");
        let v6_req = build_request(&v6);
        assert!(v6_req.windows(2).any(|w| w == b"\r\n") || v6_req.starts_with(b"GET /x HTTP/1.1\r\n"));
        assert!(String::from_utf8_lossy(&v6_req).contains("Host: [::1]:9000"));
    }

    // --- Chunked decoder ------------------------------------------------------

    #[test]
    fn decode_chunked_single_chunk() {
        let raw = b"5\r\nhello\r\n0\r\n\r\n";
        match decode_chunked(raw, 1024).expect("decode ok") {
            DecodeOutcome::Complete { body, consumed } => {
                assert_eq!(body, b"hello");
                assert_eq!(consumed, raw.len());
            }
            DecodeOutcome::Incomplete => panic!("expected complete"),
        }
        // Empty chunked body.
        match decode_chunked(b"0\r\n\r\n", 1024).expect("decode ok") {
            DecodeOutcome::Complete { body, consumed } => {
                assert!(body.is_empty());
                assert_eq!(consumed, 5);
            }
            DecodeOutcome::Incomplete => panic!("expected complete"),
        }
    }

    #[test]
    fn decode_chunked_multi_chunk_extensions_and_trailers() {
        let raw = b"3;a=b\r\nabc\r\n2\r\nde\r\nA\r\n0123456789\r\n0\r\nX-Trailer: v\r\n\r\n";
        match decode_chunked(raw, 1024).expect("decode ok") {
            DecodeOutcome::Complete { body, consumed } => {
                assert_eq!(body, b"abcde0123456789");
                assert_eq!(consumed, raw.len());
            }
            DecodeOutcome::Incomplete => panic!("expected complete"),
        }
        // Bare LF line endings are tolerated.
        match decode_chunked(b"5\nhello\n0\n\n", 1024).expect("decode ok") {
            DecodeOutcome::Complete { body, consumed } => {
                assert_eq!(body, b"hello");
                assert_eq!(consumed, 11);
            }
            DecodeOutcome::Incomplete => panic!("expected complete"),
        }
    }

    #[test]
    fn decode_chunked_incomplete_prefixes() {
        for raw in [
            &b""[..],
            &b"5"[..],
            &b"5\r"[..],
            &b"5\r\n"[..],
            &b"5\r\nhel"[..],
            &b"5\r\nhello"[..],
            &b"5\r\nhello\r"[..],
            &b"5\r\nhello\r\n"[..],
            &b"5\r\nhello\r\n0\r\n"[..],
            &b"5\r\nhello\r\n0\r\nX-T: v\r\n"[..],
        ] {
            assert_eq!(
                decode_chunked(raw, 1024).expect("prefix should not error"),
                DecodeOutcome::Incomplete,
                "raw={raw:?}"
            );
        }
    }

    #[test]
    fn decode_chunked_invalid_inputs() {
        // Non-hex size.
        assert!(matches!(
            decode_chunked(b"zz\r\nhello\r\n", 1024),
            Err(CliError::MalformedResponse(_))
        ));
        // Hex with sign or 0x prefix is invalid.
        for bad in [&b"-1\r\n"[..], &b"0x5\r\n"[..], &b" 5\r\n"[..], &b"5 extra\r\n"[..]] {
            assert!(
                matches!(decode_chunked(bad, 1024), Err(CliError::MalformedResponse(_))),
                "bad={bad:?}"
            );
        }
        // Missing line ending after chunk data.
        assert!(matches!(
            decode_chunked(b"5\r\nhelloXX", 1024),
            Err(CliError::MalformedResponse(_))
        ));
        // Oversized line.
        let long = [b'x'; 4096];
        assert!(matches!(
            decode_chunked(&long, 1024),
            Err(CliError::TooLarge(_))
        ));
        // Decoded size over the cap.
        assert!(matches!(
            decode_chunked(b"5\r\nhello\r\n0\r\n\r\n", 3),
            Err(CliError::TooLarge(_))
        ));
        // Size overflow.
        assert!(matches!(
            decode_chunked(b"FFFFFFFFFFFFFFFFF\r\n", 1024),
            Err(CliError::MalformedResponse(_))
        ));
    }

    // --- Response parsing -----------------------------------------------------

    #[test]
    fn parse_http_response_content_length_case_insensitive() {
        let raw = b"HTTP/1.1 200 OK\r\nCONTENT-LENGTH: 5\r\nContent-Type: TEXT/HTML\r\n\r\nhello";
        let parsed = assert_complete(raw, 1024);
        assert_eq!(parsed.head.status, 200);
        assert_eq!(parsed.head.reason, "OK");
        assert_eq!(parsed.framing, BodyFraming::ContentLength(5));
        assert_eq!(parsed.body, b"hello");
        assert_eq!(parsed.head.header("Content-Type"), Some("TEXT/HTML"));
        assert_eq!(parsed.head.header("content-type"), Some("TEXT/HTML"));
        assert_eq!(parsed.head.header("no-such-header"), None);
        // Extra bytes after the declared body are ignored.
        assert_eq!(parsed.body, b"hello");
    }

    #[test]
    fn parse_http_response_chunked() {
        let raw =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n3\r\n wo\r\n0\r\n\r\n";
        let parsed = assert_complete(raw, 1024);
        assert_eq!(parsed.framing, BodyFraming::Chunked);
        assert_eq!(parsed.body, b"hello wo");
    }

    #[test]
    fn parse_http_response_until_close() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<body bytes>";
        let parsed = assert_complete(raw, 1024);
        assert_eq!(parsed.framing, BodyFraming::UntilClose);
        assert_eq!(parsed.body, b"<body bytes>");
        // Over the cap is an error.
        assert!(matches!(
            parse_http_response(raw, 4),
            Err(CliError::TooLarge(_))
        ));
    }

    #[test]
    fn parse_http_response_need_more_prefixes() {
        for raw in [
            &b""[..],
            &b"HTTP/1.1 200 OK\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhel"[..],
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel"[..],
        ] {
            assert_eq!(
                parse_http_response(raw, 1024).expect("prefix should not error"),
                ResponseParse::NeedMore,
                "raw={raw:?}"
            );
        }
    }

    #[test]
    fn parse_http_response_malformed() {
        // Bad status lines.
        for raw in [
            &b"HTTP/2.0 200 OK\r\n\r\n"[..],
            &b"HTTP/1.1 abc OK\r\n\r\n"[..],
            &b"HTTP/1.1 20 OK\r\n\r\n"[..],
            &b"HTTP/1.1 2000 OK\r\n\r\n"[..],
            &b"HTTP/1.1 99 Low\r\n\r\n"[..],
            &b"garbage\r\n\r\n"[..],
        ] {
            assert!(
                matches!(parse_http_response(raw, 1024), Err(CliError::MalformedResponse(_))),
                "raw={raw:?}"
            );
        }
        // Malformed header lines.
        for raw in [
            &b"HTTP/1.1 200 OK\r\nNoColonHere\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\n: empty-name\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nBad Name: v\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nX-A: v\r\n folded\r\n\r\n"[..],
        ] {
            assert!(
                matches!(parse_http_response(raw, 1024), Err(CliError::MalformedResponse(_))),
                "raw={raw:?}"
            );
        }
        // Conflicting and invalid Content-Length.
        assert!(matches!(
            parse_http_response(
                b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\ncontent-length: 6\r\n\r\nhello!",
                1024
            ),
            Err(CliError::MalformedResponse(_))
        ));
        assert!(matches!(
            parse_http_response(b"HTTP/1.1 200 OK\r\nContent-Length: abc\r\n\r\n", 1024),
            Err(CliError::MalformedResponse(_))
        ));
        // Declared length over the cap.
        assert!(matches!(
            parse_http_response(b"HTTP/1.1 200 OK\r\nContent-Length: 999\r\n\r\n", 16),
            Err(CliError::TooLarge(_))
        ));
        // Unsupported transfer coding.
        assert!(matches!(
            parse_http_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n", 1024),
            Err(CliError::MalformedResponse(_))
        ));
    }

    #[test]
    fn parse_http_response_bodyless_statuses() {
        // 204 keeps an empty body even with a bogus Content-Length.
        let raw = b"HTTP/1.1 204 No Content\r\nContent-Length: 5\r\n\r\n";
        let parsed = assert_complete(raw, 1024);
        assert_eq!(parsed.framing, BodyFraming::Empty);
        assert!(parsed.body.is_empty());
        // 304 likewise.
        let raw = b"HTTP/1.0 304 Not Modified\r\nContent-Length: 5\r\n\r\nnever sent";
        let parsed = assert_complete(raw, 1024);
        assert_eq!(parsed.framing, BodyFraming::Empty);
        assert!(parsed.body.is_empty());
    }

    #[test]
    fn parse_http_response_no_reason_phrase() {
        let raw = b"HTTP/1.1 200 \r\n\r\n";
        let parsed = assert_complete(raw, 1024);
        assert_eq!(parsed.head.status, 200);
        assert_eq!(parsed.head.reason, "");
        assert!(parsed.body.is_empty());
        assert_eq!(parsed.framing, BodyFraming::UntilClose);
    }

    // --- Redirect resolution ---------------------------------------------------

    #[test]
    fn resolve_location_relative_and_absolute() {
        let base = parse_url("http://h.example/a/b/page.html").expect("base url");

        // Relative to the base path directory.
        let next = resolve_location(&base, "next.html").expect("resolve ok");
        assert_eq!(next.to_string(), "http://h.example/a/b/next.html");

        // Dot segments are removed.
        let up = resolve_location(&base, "../up/x.css").expect("resolve ok");
        assert_eq!(up.to_string(), "http://h.example/a/up/x.css");

        // Absolute path with query.
        let abs = resolve_location(&base, "/z?y=1").expect("resolve ok");
        assert_eq!(abs.to_string(), "http://h.example/z?y=1");

        // Query-only Location keeps the base path.
        let q = resolve_location(&base, "?x=2").expect("resolve ok");
        assert_eq!(q.to_string(), "http://h.example/a/b/page.html?x=2");

        // Fragment is dropped.
        let frag = resolve_location(&base, "next.html#frag").expect("resolve ok");
        assert_eq!(frag.to_string(), "http://h.example/a/b/next.html");

        // Scheme-relative.
        let scheme_rel = resolve_location(&base, "//other:81/p").expect("resolve ok");
        assert_eq!(scheme_rel.to_string(), "http://other:81/p");

        // Absolute http URL.
        let abs_url = resolve_location(&base, "http://other.example/x").expect("resolve ok");
        assert_eq!(abs_url.to_string(), "http://other.example/x");

        // Base with a port keeps it. Per RFC 3986 the base's last path
        // segment is dropped, so `/a/b` + `c.html` resolves to `/a/c.html`.
        let ported = parse_url("http://h.example:8080/a/b").expect("base url");
        let kept = resolve_location(&ported, "c.html").expect("resolve ok");
        assert_eq!(kept.to_string(), "http://h.example:8080/a/c.html");
    }

    #[test]
    fn resolve_location_rejects_https_and_invalid() {
        let base = parse_url("http://h.example/a/").expect("base url");
        assert!(matches!(
            resolve_location(&base, "https://secure.example/"),
            Err(CliError::HttpsUnsupported(_))
        ));
        assert!(matches!(
            resolve_location(&base, ""),
            Err(CliError::InvalidRedirect(_))
        ));
        assert!(matches!(
            resolve_location(&base, "http://exa mple.com/"),
            Err(CliError::InvalidRedirect(_))
        ));
    }

    // --- Local TCP integration -------------------------------------------------

    /// Spawn a thread serving one HTTP response per accepted connection,
    /// with a closure that produces the raw response for request number n.
    fn spawn_server(
        respond: impl Fn(usize) -> Vec<u8> + Send + 'static,
    ) -> (u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
        let port = listener.local_addr().expect("local addr").port();
        let handle = thread::spawn(move || {
            for n in 0..8 {
                let Ok((mut sock, _)) = listener.accept() else {
                    return;
                };
                let _ = sock.set_read_timeout(Some(Duration::from_secs(5)));
                // Drain the request (bounded) before responding.
                let mut req = Vec::new();
                let mut byte = [0u8; 1024];
                loop {
                    match sock.read(&mut byte) {
                        Ok(0) => break,
                        Ok(k) => {
                            req.extend_from_slice(&byte[..k]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                            if req.len() > 16 * 1024 {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let _ = sock.write_all(&respond(n));
                let _ = sock.flush();
                // Dropping `sock` closes the connection.
            }
        });
        (port, handle)
    }

    fn localhost_url(port: u16, path: &str) -> Url {
        parse_url(&format!("http://127.0.0.1:{port}{path}")).expect("valid test url")
    }

    #[test]
    fn fetch_rejects_https_without_network() {
        let url = parse_url("https://example.com/").expect("parses");
        match fetch(&url, &test_fetch_opts(1024)) {
            Err(CliError::HttpsUnsupported(_)) => {}
            other => panic!("expected HttpsUnsupported, got {other:?}"),
        }
    }

    #[test]
    fn fetch_connection_refused_is_clean_error() {
        // Bind, learn the port, then drop the listener so the port is closed.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        drop(listener);
        let url = localhost_url(port, "/");
        match fetch(&url, &test_fetch_opts(1024)) {
            Err(CliError::ConnectionFailed(_)) => {}
            Err(CliError::Timeout(_)) => {}
            other => panic!("expected ConnectionFailed/Timeout, got {other:?}"),
        }
    }

    #[test]
    fn fetch_localhost_content_length() {
        let html = "<html><body><h1>Hello</h1><p>Alphex</p></body></html>";
        let body = html.as_bytes().to_vec();
        let (port, _server) = spawn_server(move |_| {
            let mut r = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                html.len()
            )
            .into_bytes();
            r.extend_from_slice(html.as_bytes());
            r
        });
        let url = localhost_url(port, "/page");
        let result = fetch(&url, &test_fetch_opts(64 * 1024)).expect("fetch should succeed");
        assert_eq!(result.status, 200);
        assert_eq!(result.redirects, 0);
        assert_eq!(result.body, body);
        assert_eq!(result.fetched_bytes, body.len());
        assert_eq!(result.final_url, url);
    }

    #[test]
    fn fetch_localhost_chunked() {
        let (port, _server) = spawn_server(move |_| {
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n6\r\nchunk \r\n4\r\nbody\r\n0\r\n\r\n"
                .to_vec()
        });
        let url = localhost_url(port, "/chunked");
        let result = fetch(&url, &test_fetch_opts(64 * 1024)).expect("fetch should succeed");
        assert_eq!(result.body, b"chunk body");
    }

    #[test]
    fn fetch_localhost_connection_close_body() {
        let (port, _server) = spawn_server(move |_| {
            b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\nno content length here"
                .to_vec()
        });
        let url = localhost_url(port, "/open");
        let result = fetch(&url, &test_fetch_opts(64 * 1024)).expect("fetch should succeed");
        assert_eq!(result.body, b"no content length here");
    }

    #[test]
    fn fetch_localhost_redirect_relative_location() {
        let (port, _server) = spawn_server(move |n| {
            if n == 0 {
                b"HTTP/1.1 301 Moved Permanently\r\nLocation: /final.html\r\nContent-Length: 0\r\n\r\n"
                    .to_vec()
            } else {
                b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\ndone!!".to_vec()
            }
        });
        let url = localhost_url(port, "/start?a=1");
        let result = fetch(&url, &test_fetch_opts(64 * 1024)).expect("fetch should succeed");
        assert_eq!(result.status, 200);
        assert_eq!(result.redirects, 1);
        assert_eq!(result.body, b"done!!");
        assert_eq!(result.final_url.path, "/final.html");
        assert_eq!(result.final_url.query, None);
    }

    #[test]
    fn fetch_localhost_redirect_loop_exceeds_limit() {
        let (port, _server) = spawn_server(move |_| {
            b"HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 0\r\n\r\n".to_vec()
        });
        let url = localhost_url(port, "/loop");
        match fetch(&url, &test_fetch_opts(64 * 1024)) {
            Err(CliError::TooManyRedirects { limit, .. }) => assert_eq!(limit, 5),
            other => panic!("expected TooManyRedirects, got {other:?}"),
        }
    }

    #[test]
    fn fetch_localhost_redirect_to_https_rejected() {
        let (port, _server) = spawn_server(move |_| {
            b"HTTP/1.1 302 Found\r\nLocation: https://secure.example/x\r\nContent-Length: 0\r\n\r\n"
                .to_vec()
        });
        let url = localhost_url(port, "/tohttps");
        match fetch(&url, &test_fetch_opts(64 * 1024)) {
            Err(CliError::HttpsUnsupported(_)) => {}
            other => panic!("expected HttpsUnsupported, got {other:?}"),
        }
    }

    #[test]
    fn fetch_localhost_non_2xx_is_error() {
        let (port, _server) = spawn_server(move |_| {
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec()
        });
        let url = localhost_url(port, "/missing");
        match fetch(&url, &test_fetch_opts(64 * 1024)) {
            Err(CliError::NonSuccess { status, reason, .. }) => {
                assert_eq!(status, 404);
                assert_eq!(reason, "Not Found");
            }
            other => panic!("expected NonSuccess, got {other:?}"),
        }
    }

    #[test]
    fn fetch_localhost_max_bytes_enforced() {
        let (port, _server) = spawn_server(move |_| {
            b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n"
                .iter()
                .chain([b'x'; 100].iter())
                .copied()
                .collect::<Vec<u8>>()
        });
        let url = localhost_url(port, "/big");
        match fetch(&url, &test_fetch_opts(10)) {
            Err(CliError::TooLarge(_)) => {}
            other => panic!("expected TooLarge, got {other:?}"),
        }
    }

    #[test]
    fn fetch_localhost_truncated_body_is_error() {
        // Declares 100 bytes but closes after 3.
        let (port, _server) = spawn_server(move |_| {
            b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nabc".to_vec()
        });
        let url = localhost_url(port, "/truncated");
        match fetch(&url, &test_fetch_opts(1024)) {
            Err(CliError::TruncatedResponse(_)) => {}
            other => panic!("expected TruncatedResponse, got {other:?}"),
        }
    }

    #[test]
    fn fetch_localhost_malformed_status_is_error() {
        let (port, _server) = spawn_server(move |_| {
            b"NOT-HTTP at all\r\n\r\nsomething".to_vec()
        });
        let url = localhost_url(port, "/bad");
        match fetch(&url, &test_fetch_opts(1024)) {
            Err(CliError::MalformedResponse(_)) => {}
            other => panic!("expected MalformedResponse, got {other:?}"),
        }
    }

    #[test]
    fn normalize_dot_segments_cases() {
        assert_eq!(normalize_dot_segments("/a/b"), "/a/b");
        assert_eq!(normalize_dot_segments("/a/./b"), "/a/b");
        assert_eq!(normalize_dot_segments("/a/../b"), "/b");
        assert_eq!(normalize_dot_segments("/a/b/.."), "/a/");
        assert_eq!(normalize_dot_segments("/a/b/."), "/a/b/");
        assert_eq!(normalize_dot_segments("/a//b"), "/a//b");
        assert_eq!(normalize_dot_segments("/"), "/");
        assert_eq!(normalize_dot_segments("/../.."), "/");
    }
}
