use super::{
    Framing, H2_PREFACE, MAX_HEAD_SIZE, MAX_HEADERS, ParseError, ReadBuffer,
    framing::{AnswerFields, RawHeader, RequestFields},
    head::{Partial, Step, fields, request_head, response_head},
};
use crate::header::{self, HeaderMap, HeaderName, HeaderValue};
use crate::method::Method;
use crate::status::StatusCode;
use crate::uri::Uri;
use crate::version::Version;
use crate::{request, response};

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
                let Some(ParsedResponse { parts, reason, fields }) = parse_response(buffer, max_headers)?
                else {
                    return Ok(None);
                };
                if let Some((framing, is_upgrade)) = response_framing(&parts, &fields, method)? {
                    let keep_alive = fields.keep_alive(parts.version == Version::HTTP_11) && !is_upgrade;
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
        if *b == b'\r' && rest.starts_with(b"\n\r\n") || *b == b'\n' && (rest.starts_with(b"\n") || rest.starts_with(b"\r\n")) {
            return true;
        }
    }
    false
}

fn settle<T>(step: Step<T>) -> Result<Option<T>, ParseError> {
    match step {
        Ok(value) => Ok(Some(value)),
        Err(Ok(Partial)) => Ok(None),
        Err(Err(e)) => Err(e),
    }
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

fn version_of(is_http_11: bool) -> Version {
    if is_http_11 { Version::HTTP_11 } else { Version::HTTP_10 }
}

/// The longest target.
const MAX_URI_LEN: usize = 65534;

fn parse_request(
    buffer: &mut ReadBuffer,
    max_headers: usize,
) -> Result<Option<RequestHead>, ParseError> {
    let Some(raw) = settle(request_head(max_headers, buffer.as_slice()))? else {
        return Ok(None);
    };
    if raw.line.target.len() > MAX_URI_LEN {
        return Err(ParseError::UriTooLong);
    }
    let mut parts = request::Parts::default();
    parts.method = Method::from_bytes(raw.line.method).map_err(|_| ParseError::Method)?;
    parts.uri = Uri::try_from(raw.line.target).map_err(|_| ParseError::Uri)?;
    let is_http_11 = raw.line.is_http_11;
    parts.version = version_of(is_http_11);
    let fields = RequestFields::read(raw.headers.as_slice(), is_http_11)?;
    let framing = fields.framing()?;
    let wants_upgrade = if fields.upgrades { is_http_11 } else { parts.method == Method::CONNECT };
    // Only the length that counts stays, and only once.
    let mut may_add_length = fields.keeps_length();
    parts.headers.reserve(raw.headers.len());
    for raw_header in &raw.headers {
        let (name, value) = raw_header.parse()?;
        if name == header::CONTENT_LENGTH {
            if !may_add_length {
                continue;
            }
            may_add_length = false;
        }
        parts.headers.append(name, value);
    }
    let head = RequestHead {
        parts,
        framing,
        expects_continue: fields.expects_continue,
        keep_alive: fields.keep_alive(is_http_11),
        wants_upgrade,
    };
    let size = buffer.len() - raw.rest.len();
    buffer.consume(size);
    Ok(Some(head))
}

struct ParsedResponse {
    parts: response::Parts,
    reason: Option<String>,
    fields: AnswerFields,
}

fn parse_response(
    buffer: &mut ReadBuffer,
    max_headers: usize,
) -> Result<Option<ParsedResponse>, ParseError> {
    let Some(raw) = settle(response_head(max_headers, buffer.as_slice()))? else {
        return Ok(None);
    };
    let mut parts = response::Parts::default();
    parts.status = StatusCode::from_bytes(raw.status).map_err(|_| ParseError::Status)?;
    parts.version = version_of(raw.is_http_11);
    let reason = if raw.reason.is_ascii() {
        raw.reason
    } else {
        &raw.reason[..0]
    };
    let reason = match std::str::from_utf8(reason) {
        Ok(text) if parts.status.canonical_reason() != Some(text) => Some(text.to_string()),
        _ => None,
    };
    let fields = AnswerFields::read(raw.headers.as_slice());
    parts.headers.reserve(raw.headers.len());
    for raw_header in &raw.headers {
        let (name, value) = raw_header.parse()?;
        // The transfer-encoding overrides it.
        if name != header::CONTENT_LENGTH || !fields.has_coding() {
            parts.headers.append(name, value);
        }
    }
    let size = buffer.len() - raw.rest.len();
    buffer.consume(size);
    Ok(Some(ParsedResponse { parts, reason, fields }))
}

/// How the body ends, and whether the connection changes its protocol. None for an informational
/// response, which another follows.
fn response_framing(
    parts: &response::Parts,
    fields: &AnswerFields,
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
    Ok(Some((fields.framing(parts.version == Version::HTTP_11)?, false)))
}

/// The `count` headers of a trailer section with the empty line at its end. All values of a name
/// stay.
pub(super) fn parse_trailers(bytes: &[u8], count: usize) -> Option<HeaderMap> {
    let (raw, _) = settle(fields(count, bytes)).ok()??;
    let mut trailers = HeaderMap::new();
    for raw_header in &raw {
        let (name, value) = raw_header.parse().ok()?;
        trailers.append(name, value);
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
