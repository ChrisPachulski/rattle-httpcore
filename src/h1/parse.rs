use std::fmt;

use super::{
    H2_PREFACE, MAX_HEAD_SIZE, MAX_HEADERS, ReadBuffer, content_length, has_option, is_chunked,
    parse_length,
};
use crate::header::{self, HeaderMap, HeaderName, HeaderValue};
use crate::method::{Method, is_token};
use crate::status::StatusCode;
use crate::uri::Uri;
use crate::version::Version;
use crate::{request, response};

/// How the end of a message's body is found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// After so many bytes. Zero is no body.
    Length(u64),
    Chunked,
    /// At the end of the connection. Only a response can have this.
    UntilClose,
}

/// The largest `content-length`.
const MAX_LENGTH: u64 = u64::MAX - 2;

impl Framing {
    fn length(length: u64) -> Result<Framing, ParseError> {
        if length <= MAX_LENGTH {
            Ok(Framing::Length(length))
        } else {
            Err(ParseError::TooLarge)
        }
    }
}

/// Why the start of what came in is no message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    Method,
    Uri,
    UriTooLong,
    Version,
    /// It starts with `H2_PREFACE`.
    VersionH2,
    Status,
    /// A header or a line break is malformed.
    Header,
    ContentLengthInvalid,
    TransferEncodingInvalid,
    TransferEncodingUnexpected,
    /// Too many headers, or too long a head.
    TooLarge,
}

impl ParseError {
    /// What a server answers. None means that it only closes the connection.
    pub fn status(&self) -> Option<StatusCode> {
        match self {
            ParseError::VersionH2 | ParseError::Status => None,
            ParseError::TooLarge => Some(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE),
            ParseError::UriTooLong => Some(StatusCode::URI_TOO_LONG),
            _ => Some(StatusCode::BAD_REQUEST),
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ParseError::Method => "invalid HTTP method parsed",
            ParseError::Uri => "invalid URI",
            ParseError::UriTooLong => "URI too long",
            ParseError::Version => "invalid HTTP version parsed",
            ParseError::VersionH2 => "invalid HTTP version parsed (found HTTP2 preface)",
            ParseError::Status => "invalid HTTP status-code parsed",
            ParseError::Header => "invalid HTTP header parsed",
            ParseError::ContentLengthInvalid => "invalid content-length parsed",
            ParseError::TransferEncodingInvalid => "invalid transfer-encoding parsed",
            ParseError::TransferEncodingUnexpected => "unexpected transfer-encoding parsed",
            ParseError::TooLarge => "message head is too large",
        })
    }
}

impl std::error::Error for ParseError {}

/// The head of a request, and what it says about the rest.
#[derive(Debug)]
pub struct RequestHead {
    pub parts: request::Parts,
    pub framing: Framing,
    /// The client waits for `100 Continue` before it sends the body.
    pub expects_continue: bool,
    /// The client accepts another response on this connection.
    pub keep_alive: bool,
    /// It is a `CONNECT`, or has an `upgrade` header.
    pub wants_upgrade: bool,
}

/// The head of a response, and what it says about the rest.
#[derive(Debug)]
pub struct ResponseHead {
    pub parts: response::Parts,
    /// The words after the status, if they aren't the usual ones. Empty if they aren't ASCII.
    pub reason: Option<String>,
    pub framing: Framing,
    /// The server accepts another request on this connection.
    pub keep_alive: bool,
    /// The connection speaks another protocol from here on.
    pub is_upgrade: bool,
}

/// Takes heads off a buffer. Keep one per connection.
#[derive(Debug)]
pub struct HeadReader {
    /// How much there was at the last try. Only what came since can complete the head.
    tried: usize,
    max_headers: usize,
    max_size: usize,
}

impl Default for HeadReader {
    fn default() -> HeadReader {
        HeadReader::new()
    }
}

impl HeadReader {
    pub fn new() -> HeadReader {
        HeadReader {
            tried: 0,
            max_headers: MAX_HEADERS,
            max_size: MAX_HEAD_SIZE,
        }
    }

    /// Other limits than `MAX_HEADERS` and `MAX_HEAD_SIZE`.
    pub fn with_limits(max_headers: usize, max_size: usize) -> HeadReader {
        HeadReader {
            tried: 0,
            max_headers,
            max_size,
        }
    }

    /// The next request's head, or None if more has to be read first.
    pub fn request(&mut self, buffer: &mut ReadBuffer) -> Result<Option<RequestHead>, ParseError> {
        self.read(buffer, |buffer, max_headers| {
            match parse_request(buffer, max_headers) {
                Err(_) if buffer.as_slice().starts_with(H2_PREFACE) => Err(ParseError::VersionH2),
                result => result,
            }
        })
    }

    /// The next response's head, or None if more has to be read first. Informational responses
    /// are skipped. How the body ends depends on the request's method.
    pub fn response(
        &mut self,
        buffer: &mut ReadBuffer,
        method: &Method,
    ) -> Result<Option<ResponseHead>, ParseError> {
        self.read(buffer, |buffer, max_headers| {
            loop {
                let Some((parts, reason, keep_alive)) = parse_response(buffer, max_headers)? else {
                    return Ok(None);
                };
                if let Some((framing, is_upgrade)) = response_framing(&parts, method)? {
                    let keep_alive = keep_alive && !is_upgrade;
                    return Ok(Some(ResponseHead {
                        parts,
                        reason,
                        framing,
                        keep_alive,
                        is_upgrade,
                    }));
                }
                if buffer.is_empty() {
                    return Ok(None);
                }
            }
        })
    }

    fn read<T, F>(&mut self, buffer: &mut ReadBuffer, parse: F) -> Result<Option<T>, ParseError>
    where
        F: FnOnce(&mut ReadBuffer, usize) -> Result<Option<T>, ParseError>,
    {
        let may_be_complete = !buffer.is_empty()
            && (self.tried == 0 || has_empty_line(buffer.as_slice(), self.tried));
        if may_be_complete && let Some(head) = parse(buffer, self.max_headers)? {
            self.tried = 0;
            return Ok(Some(head));
        }
        self.tried = buffer.len();
        if buffer.len() >= self.max_size {
            Err(ParseError::TooLarge)
        } else {
            Ok(None)
        }
    }
}

/// Whether an empty line ends in what came after the first `tried` bytes.
fn has_empty_line(all: &[u8], tried: usize) -> bool {
    let recent = &all[tried.saturating_sub(3)..];
    for (i, b) in recent.iter().enumerate() {
        let rest = &recent[i + 1..];
        if *b == b'\r' && rest.starts_with(b"\n\r\n") || *b == b'\n' && rest.starts_with(b"\n") {
            return true;
        }
    }
    false
}

/// A step that found no error, but needs more bytes to go on.
struct Partial;

/// `Err(Ok(Partial))` is no error yet, so that `?` passes both on.
type Step<T> = Result<T, Result<Partial, ParseError>>;

fn settle<T>(step: Step<T>) -> Result<Option<T>, ParseError> {
    match step {
        Ok(value) => Ok(Some(value)),
        Err(Ok(Partial)) => Ok(None),
        Err(Err(e)) => Err(e),
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Cursor<'a> {
        Cursor { bytes, at: 0 }
    }

    fn next(&mut self) -> Step<u8> {
        if self.at < self.bytes.len() {
            self.at += 1;
            Ok(self.bytes[self.at - 1])
        } else {
            Err(Ok(Partial))
        }
    }

    fn expect(&mut self, byte: u8, or: ParseError) -> Step<()> {
        if self.next()? == byte {
            Ok(())
        } else {
            Err(Err(or))
        }
    }

    fn skip_while<F: Fn(u8) -> bool>(&mut self, is_part: F) {
        while self.at < self.bytes.len() && is_part(self.bytes[self.at]) {
            self.at += 1;
        }
    }

    /// From an earlier position to `back` bytes before this one.
    fn since(&self, start: usize, back: usize) -> &'a [u8] {
        &self.bytes[start..self.at - back]
    }

    fn skip_empty_lines(&mut self) -> Step<()> {
        loop {
            match self.next()? {
                b'\r' => self.expect(b'\n', ParseError::Header)?,
                b'\n' => {}
                _ => {
                    self.at -= 1;
                    return Ok(());
                }
            }
        }
    }

    /// 0 for HTTP/1.0 and 1 for HTTP/1.1.
    fn version(&mut self) -> Step<Version> {
        let rest = &self.bytes[self.at..];
        if rest.len() < 8 {
            let expected = b"HTTP/1.";
            let count = rest.len().min(expected.len());
            if rest[..count] == expected[..count] {
                return Err(Ok(Partial));
            }
            return Err(Err(ParseError::Version));
        }
        self.at += 8;
        match &rest[..8] {
            b"HTTP/1.1" => Ok(Version::HTTP_11),
            b"HTTP/1.0" => Ok(Version::HTTP_10),
            _ => Err(Err(ParseError::Version)),
        }
    }

    fn new_line(&mut self) -> Step<()> {
        match self.next()? {
            b'\r' => self.expect(b'\n', ParseError::Header),
            b'\n' => Ok(()),
            _ => Err(Err(ParseError::Header)),
        }
    }

    /// Everything up to the empty line, and that.
    fn headers(&mut self, max: usize) -> Step<Vec<RawHeader<'a>>> {
        let mut headers: Vec<RawHeader<'a>> = Vec::with_capacity(max.min(16));
        loop {
            let start = self.at;
            match self.next()? {
                b'\r' => {
                    self.expect(b'\n', ParseError::Header)?;
                    return Ok(headers);
                }
                b'\n' => return Ok(headers),
                first if !is_token(first) => return Err(Err(ParseError::Header)),
                _ => {}
            }
            self.skip_while(is_token);
            self.expect(b':', ParseError::Header)?;
            let name = self.since(start, 1);
            self.skip_while(|b| b == b' ' || b == b'\t');
            let start = self.at;
            self.skip_while(header::is_valid_value_byte);
            let value = self.since(start, 0);
            self.new_line()?;
            if headers.len() == max {
                return Err(Err(ParseError::TooLarge));
            }
            headers.push(RawHeader {
                name,
                value: trim_end(value),
            });
        }
    }
}

struct RawHeader<'a> {
    name: &'a [u8],
    value: &'a [u8],
}

impl RawHeader<'_> {
    fn parse(&self) -> Result<(HeaderName, HeaderValue), ParseError> {
        let Ok(name) = HeaderName::from_bytes(self.name) else {
            // It has only good bytes, so it is too long.
            return Err(ParseError::TooLarge);
        };
        match HeaderValue::from_bytes(self.value) {
            Ok(value) => Ok((name, value)),
            Err(_) => Err(ParseError::Header),
        }
    }
}

fn trim_end(value: &[u8]) -> &[u8] {
    match value.iter().rposition(|b| *b != b' ' && *b != b'\t') {
        Some(last) => &value[..last + 1],
        None => &value[..0],
    }
}

struct RawRequest<'a> {
    method: &'a [u8],
    target: &'a [u8],
    version: Version,
    headers: Vec<RawHeader<'a>>,
    size: usize,
}

fn raw_request(bytes: &[u8], max_headers: usize) -> Step<RawRequest<'_>> {
    let mut cursor = Cursor::new(bytes);
    cursor.skip_empty_lines()?;
    let start = cursor.at;
    cursor.skip_while(is_token);
    if cursor.next()? != b' ' || cursor.at == start + 1 {
        return Err(Err(ParseError::Method));
    }
    let method = cursor.since(start, 1);
    let start = cursor.at;
    cursor.skip_while(|b| b > b' ' && b != 0x7f);
    if cursor.next()? != b' ' || cursor.at == start + 1 {
        return Err(Err(ParseError::Uri));
    }
    let target = cursor.since(start, 1);
    if std::str::from_utf8(target).is_err() {
        return Err(Err(ParseError::Uri));
    }
    let version = cursor.version()?;
    cursor.new_line()?;
    let headers = cursor.headers(max_headers)?;
    Ok(RawRequest {
        method,
        target,
        version,
        headers,
        size: cursor.at,
    })
}

/// The longest target.
const MAX_URI_LEN: usize = 65534;

fn parse_request(
    buffer: &mut ReadBuffer,
    max_headers: usize,
) -> Result<Option<RequestHead>, ParseError> {
    let Some(raw) = settle(raw_request(buffer.as_slice(), max_headers))? else {
        return Ok(None);
    };
    if raw.target.len() > MAX_URI_LEN {
        return Err(ParseError::UriTooLong);
    }
    let mut parts = request::Parts::default();
    parts.method = Method::from_bytes(raw.method).map_err(|_| ParseError::Method)?;
    parts.uri = Uri::try_from(raw.target).map_err(|_| ParseError::Uri)?;
    parts.version = raw.version;
    let is_http_11 = raw.version == Version::HTTP_11;
    let mut head = RequestHead {
        framing: Framing::Length(0),
        expects_continue: false,
        keep_alive: is_http_11,
        wants_upgrade: parts.method == Method::CONNECT,
        parts,
    };
    let mut length: Option<u64> = None;
    // Whether there is a transfer-encoding, and whether the last one ends in chunked.
    let mut chunked: Option<bool> = None;
    head.parts.headers.reserve(raw.headers.len());
    for raw_header in &raw.headers {
        let (name, value) = raw_header.parse()?;
        match name {
            header::TRANSFER_ENCODING => {
                if !is_http_11 {
                    return Err(ParseError::TransferEncodingUnexpected);
                }
                chunked = Some(is_chunked(&value));
                if chunked == Some(true) {
                    head.framing = Framing::Chunked;
                }
            }
            header::CONTENT_LENGTH => {
                // One after a transfer-encoding is ignored, and left out.
                if chunked.is_some() {
                    continue;
                }
                let found =
                    parse_length(value.as_bytes()).ok_or(ParseError::ContentLengthInvalid)?;
                if let Some(known) = length {
                    if known != found {
                        return Err(ParseError::ContentLengthInvalid);
                    }
                    // The same one again is left out.
                    continue;
                }
                head.framing = Framing::length(found)?;
                length = Some(found);
            }
            header::CONNECTION => {
                head.keep_alive = if head.keep_alive {
                    !has_option(&value, "close")
                } else {
                    has_option(&value, "keep-alive")
                };
            }
            header::EXPECT => {
                head.expects_continue = value.as_bytes().eq_ignore_ascii_case(b"100-continue");
            }
            header::UPGRADE => head.wants_upgrade = is_http_11,
            _ => {}
        }
        head.parts.headers.append(name, value);
    }
    if chunked == Some(false) {
        return Err(ParseError::TransferEncodingInvalid);
    }
    let size = raw.size;
    buffer.consume(size);
    Ok(Some(head))
}

struct RawResponse<'a> {
    version: Version,
    status: &'a [u8],
    reason: &'a [u8],
    headers: Vec<RawHeader<'a>>,
    size: usize,
}

fn raw_response(bytes: &[u8], max_headers: usize) -> Step<RawResponse<'_>> {
    let mut cursor = Cursor::new(bytes);
    cursor.skip_empty_lines()?;
    let version = cursor.version()?;
    cursor.expect(b' ', ParseError::Version)?;
    let start = cursor.at;
    for _ in 0..3 {
        if !cursor.next()?.is_ascii_digit() {
            return Err(Err(ParseError::Status));
        }
    }
    let status = cursor.since(start, 0);
    let start = cursor.at;
    let reason = match cursor.next()? {
        b' ' => {
            cursor.skip_while(header::is_valid_value_byte);
            &bytes[start + 1..cursor.at]
        }
        _ => {
            cursor.at = start;
            &bytes[start..start]
        }
    };
    match cursor.next()? {
        b'\r' => cursor.expect(b'\n', ParseError::Status)?,
        b'\n' => {}
        _ => return Err(Err(ParseError::Status)),
    }
    let headers = cursor.headers(max_headers)?;
    Ok(RawResponse {
        version,
        status,
        reason,
        headers,
        size: cursor.at,
    })
}

type ParsedResponse = (response::Parts, Option<String>, bool);

fn parse_response(
    buffer: &mut ReadBuffer,
    max_headers: usize,
) -> Result<Option<ParsedResponse>, ParseError> {
    let Some(raw) = settle(raw_response(buffer.as_slice(), max_headers))? else {
        return Ok(None);
    };
    let mut parts = response::Parts::default();
    parts.status = StatusCode::from_bytes(raw.status).map_err(|_| ParseError::Status)?;
    parts.version = raw.version;
    let reason = if raw.reason.is_ascii() {
        raw.reason
    } else {
        &raw.reason[..0]
    };
    let reason = match std::str::from_utf8(reason) {
        Ok(text) if parts.status.canonical_reason() != Some(text) => Some(text.to_string()),
        _ => None,
    };
    let mut keep_alive = raw.version == Version::HTTP_11;
    parts.headers.reserve(raw.headers.len());
    for raw_header in &raw.headers {
        let (name, value) = raw_header.parse()?;
        if name == header::CONNECTION {
            keep_alive = if keep_alive {
                !has_option(&value, "close")
            } else {
                has_option(&value, "keep-alive")
            };
        }
        parts.headers.append(name, value);
    }
    let size = raw.size;
    buffer.consume(size);
    Ok(Some((parts, reason, keep_alive)))
}

/// How the body ends, and whether the connection changes its protocol. None for an informational
/// response, which another follows.
fn response_framing(
    parts: &response::Parts,
    method: &Method,
) -> Result<Option<(Framing, bool)>, ParseError> {
    const EMPTY: Framing = Framing::Length(0);
    match parts.status.as_u16() {
        101 => return Ok(Some((EMPTY, true))),
        100..=199 => return Ok(None),
        204 | 304 => return Ok(Some((EMPTY, false))),
        _ => {}
    }
    if *method == Method::HEAD {
        return Ok(Some((EMPTY, false)));
    }
    if *method == Method::CONNECT && parts.status.is_success() {
        return Ok(Some((EMPTY, true)));
    }
    let framing = if let Some(last) = parts
        .headers
        .get_all(header::TRANSFER_ENCODING)
        .iter()
        .last()
    {
        if parts.version == Version::HTTP_10 {
            return Err(ParseError::TransferEncodingUnexpected);
        }
        if is_chunked(last) {
            Framing::Chunked
        } else {
            Framing::UntilClose
        }
    } else if let Some(length) = content_length(&parts.headers) {
        Framing::length(length)?
    } else if parts.headers.contains_key(header::CONTENT_LENGTH) {
        return Err(ParseError::ContentLengthInvalid);
    } else {
        Framing::UntilClose
    };
    Ok(Some((framing, false)))
}

/// The `count` headers of a trailer section with the empty line at its end. The last value of a name
/// wins.
pub(super) fn parse_trailers(bytes: &[u8], count: usize) -> Option<HeaderMap> {
    let mut cursor = Cursor::new(bytes);
    let raw = settle(cursor.headers(count)).ok()??;
    let mut trailers = HeaderMap::new();
    for raw_header in &raw {
        let (name, value) = raw_header.parse().ok()?;
        trailers.insert(name, value);
    }
    Some(trailers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(text: &str) -> Result<Option<RequestHead>, ParseError> {
        let mut buffer = ReadBuffer::new();
        buffer.extend_from_slice(text.as_bytes());
        HeadReader::new().request(&mut buffer)
    }

    fn response(text: &str, method: Method) -> Result<Option<ResponseHead>, ParseError> {
        let mut buffer = ReadBuffer::new();
        buffer.extend_from_slice(text.as_bytes());
        HeadReader::new().response(&mut buffer, &method)
    }

    #[test]
    fn a_request_byte_by_byte() {
        let text = "\r\n\nPUT /a?b HTTP/1.1\r\nHost: x\r\nA:\t b \t\nEmpty:\r\nConnection: x, Close\r\n\
                    Content-Length: 5\r\ncontent-length: 5\r\nExpect: 100-Continue\r\n\r\nhello";
        let mut buffer = ReadBuffer::new();
        let mut heads = HeadReader::new();
        let mut found: Option<RequestHead> = None;
        for byte in text.as_bytes() {
            buffer.extend_from_slice(&[*byte]);
            if found.is_none() {
                found = heads.request(&mut buffer).unwrap();
            }
        }
        let head = found.unwrap();
        assert_eq!(
            (head.parts.method.as_str(), head.parts.uri.to_string()),
            ("PUT", "/a?b".into())
        );
        assert_eq!(head.parts.headers["a"], "b");
        assert_eq!(head.parts.headers["empty"], "");
        assert_eq!(
            head.parts.headers.get_all("content-length").iter().count(),
            1
        );
        assert_eq!(
            (head.framing, head.expects_continue),
            (Framing::Length(5), true)
        );
        assert!(!head.keep_alive && !head.wants_upgrade);
        assert_eq!(buffer.as_slice(), b"hello");
    }

    #[test]
    fn bad_requests() {
        for (text, why) in [
            ("G@T / HTTP/1.1\r\n\r\n", ParseError::Method),
            (" / HTTP/1.1\r\n\r\n", ParseError::Method),
            ("GET  / HTTP/1.1\r\n\r\n", ParseError::Uri),
            ("GET /\x07 HTTP/1.1\r\n\r\n", ParseError::Uri),
            ("GET a/b HTTP/1.1\r\n\r\n", ParseError::Uri),
            ("GET / HTTP/1.2\r\n\r\n", ParseError::Version),
            ("GET / HTTX", ParseError::Version),
            ("GET / HTTP/1.1 \r\n\r\n", ParseError::Header),
            ("GET / HTTP/1.1\r\na b: c\r\n\r\n", ParseError::Header),
            ("GET / HTTP/1.1\r\na : c\r\n\r\n", ParseError::Header),
            ("GET / HTTP/1.1\r\n: c\r\n\r\n", ParseError::Header),
            ("GET / HTTP/1.1\r\na: b\r\n c\r\n\r\n", ParseError::Header),
            ("GET / HTTP/1.1\r\na: b\x01\r\n\r\n", ParseError::Header),
            ("GET / HTTP/1.1\r\na: b\rc\r\n\r\n", ParseError::Header),
            (
                "GET / HTTP/1.1\r\ncontent-length: -1\r\n\r\n",
                ParseError::ContentLengthInvalid,
            ),
            (
                "GET / HTTP/1.1\r\ncontent-length: 1\r\ncontent-length: 2\r\n\r\n",
                ParseError::ContentLengthInvalid,
            ),
            (
                "GET / HTTP/1.1\r\ncontent-length: 18446744073709551614\r\n\r\n",
                ParseError::TooLarge,
            ),
            (
                "GET / HTTP/1.1\r\ntransfer-encoding: gzip\r\n\r\n",
                ParseError::TransferEncodingInvalid,
            ),
            (
                "GET / HTTP/1.0\r\ntransfer-encoding: chunked\r\n\r\n",
                ParseError::TransferEncodingUnexpected,
            ),
            ("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n", ParseError::VersionH2),
        ] {
            assert_eq!(request(text).unwrap_err(), why, "{text:?}");
        }
        for text in [
            "",
            "\r",
            "GE",
            "GET /",
            "GET / ",
            "GET / HTTP/1.1",
            "GET / HTTP/1.1\r\na: b\r\n",
        ] {
            assert!(request(text).unwrap().is_none(), "{text:?}");
        }
    }

    #[test]
    fn limits() {
        let head = |count: usize| format!("GET / HTTP/1.1\r\n{}\r\n", "a: b\r\n".repeat(count));
        let full = request(head(MAX_HEADERS).as_str()).unwrap().unwrap();
        assert_eq!(full.parts.headers.len(), MAX_HEADERS);
        assert_eq!(
            request(head(MAX_HEADERS + 1).as_str()).unwrap_err(),
            ParseError::TooLarge
        );
        let long = format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(MAX_URI_LEN));
        assert_eq!(request(long.as_str()).unwrap_err(), ParseError::UriTooLong);
        let mut buffer = ReadBuffer::new();
        let mut heads = HeadReader::new();
        buffer.extend_from_slice(b"GET / HTTP/1.1\r\na: ");
        while buffer.len() < MAX_HEAD_SIZE {
            assert!(heads.request(&mut buffer).unwrap().is_none());
            buffer.extend_from_slice(&[b'a'; 1000]);
        }
        assert_eq!(
            heads.request(&mut buffer).unwrap_err(),
            ParseError::TooLarge
        );
    }

    #[test]
    fn keep_alive_and_upgrades() {
        let keeps = |text: &str| request(text).unwrap().unwrap().keep_alive;
        assert!(keeps("GET / HTTP/1.1\r\n\r\n") && !keeps("GET / HTTP/1.0\r\n\r\n"));
        assert!(keeps("GET / HTTP/1.0\r\nconnection: Keep-Alive\r\n\r\n"));
        assert!(
            request("CONNECT a:1 HTTP/1.1\r\n\r\n")
                .unwrap()
                .unwrap()
                .wants_upgrade
        );
        assert!(
            request("GET / HTTP/1.1\r\nupgrade: x\r\n\r\n")
                .unwrap()
                .unwrap()
                .wants_upgrade
        );
        assert!(
            !request("GET / HTTP/1.0\r\nupgrade: x\r\n\r\n")
                .unwrap()
                .unwrap()
                .wants_upgrade
        );
    }

    #[test]
    fn responses() {
        let head = response(
            "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 Fine\r\nContent-Length: 3\r\n\r\nabc",
            Method::GET,
        );
        let head = head.unwrap().unwrap();
        assert_eq!(
            (head.parts.status, head.reason.as_deref()),
            (StatusCode::OK, Some("Fine"))
        );
        assert_eq!((head.framing, head.keep_alive), (Framing::Length(3), true));
        let framing = |text: &str, method: Method| response(text, method).unwrap().unwrap().framing;
        assert_eq!(
            framing("HTTP/1.1 200\n\n", Method::GET),
            Framing::UntilClose
        );
        assert_eq!(
            framing("HTTP/1.1 200 OK\r\ncontent-length: 3\r\n\r\n", Method::HEAD),
            Framing::Length(0)
        );
        assert_eq!(
            framing("HTTP/1.1 304 \r\ncontent-length: 3\r\n\r\n", Method::GET),
            Framing::Length(0)
        );
        assert_eq!(
            framing(
                "HTTP/1.1 200 OK\r\ntransfer-encoding: a, chunked\r\n\r\n",
                Method::GET
            ),
            Framing::Chunked
        );
        assert_eq!(
            framing(
                "HTTP/1.1 200 OK\r\ntransfer-encoding: a\r\n\r\n",
                Method::GET
            ),
            Framing::UntilClose
        );
        let odd = response("HTTP/1.0 599 \u{e9}\r\n\r\n", Method::GET)
            .unwrap()
            .unwrap();
        assert_eq!((odd.reason.as_deref(), odd.keep_alive), (Some(""), false));
        for (text, why) in [
            ("HTTP/1.1 2000 OK\r\n\r\n", ParseError::Status),
            ("HTTP/1.1 099 OK\r\n\r\n", ParseError::Status),
            ("HTTP/1.1 20", ParseError::Status),
            ("HTTP/2.0 200 OK\r\n\r\n", ParseError::Version),
            ("HTTP/1.1\r\n", ParseError::Version),
            (
                "HTTP/1.1 200 OK\r\ncontent-length: a\r\n\r\n",
                ParseError::ContentLengthInvalid,
            ),
            (
                "HTTP/1.0 200 OK\r\ntransfer-encoding: chunked\r\n\r\n",
                ParseError::TransferEncodingUnexpected,
            ),
        ] {
            match response(text, Method::GET) {
                Err(e) => assert_eq!(e, why, "{text:?}"),
                Ok(None) => assert_eq!(text, "HTTP/1.1 20"),
                Ok(Some(_)) => panic!("{text:?}"),
            }
        }
    }
}
