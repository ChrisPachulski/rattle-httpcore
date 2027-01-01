use std::fmt;

use super::{content_length, has_option, is_chunked, parse_length};
use crate::header::{self, HeaderMap, HeaderName, HeaderValue};
use crate::method::Method;
use crate::status::StatusCode;
use crate::version::Version;
use crate::{request, response};

/// What is known about the body to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodySize {
    /// There is none.
    Empty,
    Known(u64),
    Unknown,
}

/// Writes a message's body as its head announced it.
#[derive(Clone, Debug, PartialEq)]
pub struct Encoder {
    kind: Kind,
    is_last: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// With the names that may be trailers, if the head announced any.
    Chunked(Option<Vec<HeaderName>>),
    /// So many bytes are left.
    Length(u64),
    UntilClose,
}

/// Why a head can't be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// A response with an informational status. A `500` was written in its place.
    UnsupportedStatus,
    /// `content-length` and `transfer-encoding` contradict each other, or the length is no number.
    /// Nothing was written.
    Header,
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            EncodeError::UnsupportedStatus => {
                "response has 1xx status code, not supported by server"
            }
            EncodeError::Header => "user sent unexpected header",
        })
    }
}

impl std::error::Error for EncodeError {}

impl Encoder {
    fn new(kind: Kind) -> Encoder {
        Encoder {
            kind,
            is_last: false,
        }
    }

    /// Whether the body is complete without another call.
    pub fn is_end(&self) -> bool {
        self.kind == Kind::Length(0)
    }

    /// Whether the connection has to be closed after this message.
    pub fn is_last(&self) -> bool {
        self.is_last || self.kind == Kind::UntilClose
    }

    pub fn is_chunked(&self) -> bool {
        matches!(self.kind, Kind::Chunked(_))
    }

    /// Writes `data`, which must not be empty. What goes over the announced length is dropped.
    pub fn encode(&mut self, data: &[u8], out: &mut Vec<u8>) {
        match &mut self.kind {
            Kind::Chunked(_) => {
                chunk_size(data.len(), out);
                out.extend_from_slice(data);
                out.extend_from_slice(b"\r\n");
            }
            Kind::Length(left) => {
                let count = usize::try_from(*left).unwrap_or(usize::MAX).min(data.len());
                out.extend_from_slice(&data[..count]);
                *left -= count as u64;
            }
            Kind::UntilClose => out.extend_from_slice(data),
        }
    }

    /// Ends the body. Gives how many of the announced bytes are missing.
    pub fn end(&self, out: &mut Vec<u8>) -> Result<(), u64> {
        match &self.kind {
            Kind::Chunked(_) => {
                out.extend_from_slice(b"0\r\n\r\n");
                Ok(())
            }
            Kind::Length(0) | Kind::UntilClose => Ok(()),
            Kind::Length(left) => Err(*left),
        }
    }

    /// Ends the body with those trailers that its head announced and that may be trailers. Gives
    /// false, and writes nothing, if none of them is.
    pub fn end_with_trailers(&self, trailers: HeaderMap, out: &mut Vec<u8>) -> bool {
        let Kind::Chunked(Some(announced)) = &self.kind else {
            return false;
        };
        let mut allowed = HeaderMap::new();
        for (name, value) in &trailers {
            if announced.contains(name) && may_be_trailer(name) {
                allowed.insert(name, value.clone());
            }
        }
        if allowed.is_empty() {
            return false;
        }
        out.extend_from_slice(b"0\r\n");
        write_headers(&allowed, out);
        out.extend_from_slice(b"\r\n");
        true
    }
}

fn chunk_size(size: usize, out: &mut Vec<u8>) {
    out.extend_from_slice(format!("{:X}\r\n", size).as_bytes());
}

fn may_be_trailer(name: &HeaderName) -> bool {
    !matches!(
        *name,
        header::AUTHORIZATION
            | header::CACHE_CONTROL
            | header::CONTENT_ENCODING
            | header::CONTENT_LENGTH
            | header::CONTENT_RANGE
            | header::CONTENT_TYPE
            | header::HOST
            | header::MAX_FORWARDS
            | header::SET_COOKIE
            | header::TRAILER
            | header::TRANSFER_ENCODING
            | header::TE
    )
}

fn write_headers(headers: &HeaderMap, out: &mut Vec<u8>) {
    for (name, value) in headers {
        write_header(name.as_str(), value.as_bytes(), out);
    }
}

fn write_header(name: &str, value: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b": ");
    out.extend_from_slice(value);
    out.extend_from_slice(b"\r\n");
}

/// The names in a `trailer` header.
fn trailer_names(value: &HeaderValue, names: &mut Vec<HeaderName>) {
    if let Ok(text) = value.to_str() {
        for part in text.split(',') {
            if let Ok(name) = HeaderName::from_bytes(part.trim().as_bytes()) {
                names.push(name);
            }
        }
    }
}

// --- responses -------------------------------------------------------------------------------

/// Whether a response may announce how long its body is.
fn may_have_length(method: Option<&Method>, status: StatusCode) -> bool {
    let is_tunnel = method == Some(&Method::CONNECT) && status.is_success();
    !(is_tunnel
        || status.is_informational()
        || matches!(status, StatusCode::NO_CONTENT | StatusCode::NOT_MODIFIED))
}

fn may_have_body(method: Option<&Method>, status: StatusCode) -> bool {
    may_have_length(method, status) && method != Some(&Method::HEAD)
}

/// Writes a response's head: the headers in their order, then the body's framing unless they have
/// it, then `date` unless they have that. The values of `connection`, `transfer-encoding` and
/// `trailer` are joined into one line.
///
/// `method` is that of the request, if one was understood.
pub fn encode_response(
    parts: response::Parts,
    body: BodySize,
    keep_alive: bool,
    method: Option<&Method>,
    date: Option<&str>,
    out: &mut Vec<u8>,
) -> Result<Encoder, EncodeError> {
    let status = parts.status;
    if status.is_informational() && status != StatusCode::SWITCHING_PROTOCOLS {
        let mut error = response::Parts::default();
        error.status = StatusCode::INTERNAL_SERVER_ERROR;
        write_response(error, BodySize::Empty, true, false, method, date, out)?;
        return Err(EncodeError::UnsupportedStatus);
    }
    let is_tunnel = method == Some(&Method::CONNECT) && status.is_success();
    let is_last = is_tunnel || status == StatusCode::SWITCHING_PROTOCOLS || !keep_alive;
    let start = out.len();
    let result = write_response(parts, body, is_last, is_tunnel, method, date, out);
    if result.is_err() {
        out.truncate(start);
    }
    result
}

/// Values of one name that share a line.
fn write_joined(name: &str, first: &HeaderValue, more: &[HeaderValue], out: &mut Vec<u8>) {
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b": ");
    out.extend_from_slice(first.as_bytes());
    for value in more {
        out.extend_from_slice(b", ");
        out.extend_from_slice(value.as_bytes());
    }
}

fn write_response(
    parts: response::Parts,
    body: BodySize,
    mut is_last: bool,
    has_no_framing: bool,
    method: Option<&Method>,
    date: Option<&str>,
    out: &mut Vec<u8>,
) -> Result<Encoder, EncodeError> {
    let status = parts.status;
    let is_http_10 = parts.version == Version::HTTP_10;
    out.extend_from_slice(if is_http_10 {
        b"HTTP/1.0 "
    } else {
        b"HTTP/1.1 "
    });
    out.extend_from_slice(status.as_str().as_bytes());
    out.extend_from_slice(b" ");
    out.extend_from_slice(status.canonical_reason().unwrap_or("<none>").as_bytes());
    out.extend_from_slice(b"\r\n");

    let may_be_chunked = !is_http_10 && may_have_body(method, status);
    let mut kind = Kind::Length(0);
    let mut has_framing = has_no_framing;
    let mut has_date = false;
    let mut trailers: Option<Vec<HeaderName>> = None;
    let mut headers = parts.headers.into_iter().peekable();
    while let Some((name, value)) = headers.next() {
        let Some(name) = name else {
            continue;
        };
        let mut more: Vec<HeaderValue> = Vec::new();
        while let Some((None, _)) = headers.peek() {
            if let Some((_, value)) = headers.next() {
                more.push(value);
            }
        }
        match name {
            header::CONTENT_LENGTH => {
                if has_framing {
                    return Err(EncodeError::Header);
                }
                match body {
                    // The body knows better, but the value is the caller's.
                    BodySize::Known(length) => {
                        kind = Kind::Length(length);
                        write_header("content-length", value.as_bytes(), out);
                    }
                    BodySize::Unknown => {
                        let length = parse_length(value.as_bytes()).ok_or(EncodeError::Header)?;
                        for other in &more {
                            if parse_length(other.as_bytes()) != Some(length) {
                                return Err(EncodeError::Header);
                            }
                        }
                        kind = Kind::Length(length);
                        write_header("content-length", value.as_bytes(), out);
                    }
                    BodySize::Empty if method == Some(&Method::HEAD) => {
                        if !more.is_empty() {
                            return Err(EncodeError::Header);
                        }
                        write_header("content-length", value.as_bytes(), out);
                    }
                    // Left out, whatever it says.
                    BodySize::Empty => continue,
                }
                has_framing = true;
            }
            header::TRANSFER_ENCODING => {
                if has_framing {
                    return Err(EncodeError::Header);
                }
                if !may_be_chunked {
                    continue;
                }
                has_framing = true;
                kind = Kind::Chunked(None);
                write_joined("transfer-encoding", &value, &more, out);
                if !is_chunked(more.last().unwrap_or(&value)) {
                    out.extend_from_slice(b", chunked");
                }
                out.extend_from_slice(b"\r\n");
            }
            header::CONNECTION => {
                if has_option(&value, "close") || more.iter().any(|v| has_option(v, "close")) {
                    is_last = true;
                }
                write_joined("connection", &value, &more, out);
                out.extend_from_slice(b"\r\n");
            }
            header::TRAILER => {
                if !may_be_chunked {
                    continue;
                }
                let mut names: Vec<HeaderName> = Vec::new();
                trailer_names(&value, &mut names);
                for other in &more {
                    trailer_names(other, &mut names);
                }
                trailers = Some(names);
                write_joined("trailer", &value, &more, out);
                out.extend_from_slice(b"\r\n");
            }
            _ => {
                has_date = has_date || name == header::DATE;
                write_header(name.as_str(), value.as_bytes(), out);
                for other in &more {
                    write_header(name.as_str(), other.as_bytes(), out);
                }
            }
        }
    }

    if !has_framing {
        kind = match body {
            BodySize::Unknown if may_be_chunked => {
                write_header("transfer-encoding", b"chunked", out);
                Kind::Chunked(None)
            }
            BodySize::Unknown => Kind::UntilClose,
            BodySize::Empty | BodySize::Known(0) => {
                if may_have_body(method, status) {
                    write_header("content-length", b"0", out);
                }
                Kind::Length(0)
            }
            BodySize::Known(length) if may_have_length(method, status) => {
                write_header("content-length", length.to_string().as_bytes(), out);
                Kind::Length(length)
            }
            BodySize::Known(_) => Kind::Length(0),
        };
    }
    if !may_have_body(method, status) {
        kind = Kind::Length(0);
    }
    if let Some(date) = date
        && !has_date
    {
        write_header("date", date.as_bytes(), out);
    }
    out.extend_from_slice(b"\r\n");
    if let (Kind::Chunked(_), Some(names)) = (&kind, trailers) {
        kind = Kind::Chunked(Some(names));
    }
    Ok(Encoder { kind, is_last })
}

// --- requests --------------------------------------------------------------------------------

/// Writes a request's head. The body's framing is added to its headers unless they have it. A body
/// of unknown size is sent in chunks, or not at all with a `GET`, `HEAD` or `CONNECT`.
///
/// The URI is written as it is, so pass one without scheme and host unless a proxy gets it.
pub fn encode_request(parts: &mut request::Parts, body: BodySize, out: &mut Vec<u8>) -> Encoder {
    let encoder = set_framing(parts, body);
    out.extend_from_slice(parts.method.as_str().as_bytes());
    out.extend_from_slice(b" ");
    out.extend_from_slice(parts.uri.to_string().as_bytes());
    let is_http_10 = parts.version == Version::HTTP_10;
    out.extend_from_slice(if is_http_10 {
        b" HTTP/1.0\r\n"
    } else {
        b" HTTP/1.1\r\n"
    });
    write_headers(&parts.headers, out);
    out.extend_from_slice(b"\r\n");
    encoder
}

fn set_length(headers: &mut HeaderMap, length: u64) -> Encoder {
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    Encoder::new(Kind::Length(length))
}

fn set_framing(parts: &mut request::Parts, body: BodySize) -> Encoder {
    let headers = &mut parts.headers;
    if body == BodySize::Empty {
        headers.remove(header::TRANSFER_ENCODING);
        return Encoder::new(Kind::Length(0));
    }
    let announced = content_length(headers);
    if parts.version != Version::HTTP_11 {
        headers.remove(header::TRANSFER_ENCODING);
        return match (announced, body) {
            (Some(length), _) => Encoder::new(Kind::Length(length)),
            (None, BodySize::Known(length)) => set_length(headers, length),
            _ => Encoder::new(Kind::Length(0)),
        };
    }
    if let Some(last) = headers.get_all(header::TRANSFER_ENCODING).iter().last() {
        if !is_chunked(last) {
            let mut joined = last.as_bytes().to_vec();
            joined.extend_from_slice(b", chunked");
            replace_last(
                headers,
                HeaderValue::try_from(joined).expect("both parts are valid"),
            );
        }
        if announced.is_some() {
            headers.remove(header::CONTENT_LENGTH);
        }
        return chunked_request(headers);
    }
    match (announced, body) {
        (Some(length), _) => Encoder::new(Kind::Length(length)),
        (None, BodySize::Known(length)) => set_length(headers, length),
        _ if matches!(parts.method, Method::GET | Method::HEAD | Method::CONNECT) => {
            Encoder::new(Kind::Length(0))
        }
        _ => {
            headers.insert(
                header::TRANSFER_ENCODING,
                HeaderValue::from_static("chunked"),
            );
            chunked_request(headers)
        }
    }
}

fn replace_last(headers: &mut HeaderMap, value: HeaderValue) {
    if let header::Entry::Occupied(mut entry) = headers.entry(header::TRANSFER_ENCODING)
        && let Some(last) = entry.iter_mut().last()
    {
        *last = value;
    }
}

fn chunked_request(headers: &HeaderMap) -> Encoder {
    let mut names: Vec<HeaderName> = Vec::new();
    for value in headers.get_all(header::TRAILER) {
        trailer_names(value, &mut names);
    }
    Encoder::new(Kind::Chunked(if names.is_empty() {
        None
    } else {
        Some(names)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Request, Response};

    fn parts(status: u16, headers: &[(&'static str, &str)]) -> response::Parts {
        let mut response = Response::builder().status(status);
        for (name, value) in headers {
            response = response.header(*name, *value);
        }
        response.body(()).unwrap().into_parts().0
    }

    fn written(
        parts: response::Parts,
        body: BodySize,
        keep_alive: bool,
        method: Method,
    ) -> (String, Result<Encoder, EncodeError>) {
        let mut out: Vec<u8> = Vec::new();
        let date = Some("now");
        let encoder = encode_response(parts, body, keep_alive, Some(&method), date, &mut out);
        (String::from_utf8(out).unwrap(), encoder)
    }

    #[test]
    fn framing_of_responses() {
        let head =
            |status, headers, body, method| written(parts(status, headers), body, true, method).0;
        use BodySize::{Empty, Known, Unknown};
        assert_eq!(
            head(200, &[("a", "b")], Known(3), Method::GET),
            "HTTP/1.1 200 OK\r\na: b\r\ncontent-length: 3\r\ndate: now\r\n\r\n"
        );
        assert_eq!(
            head(200, &[], Empty, Method::GET),
            "HTTP/1.1 200 OK\r\ncontent-length: 0\r\ndate: now\r\n\r\n"
        );
        assert_eq!(
            head(200, &[], Empty, Method::HEAD),
            "HTTP/1.1 200 OK\r\ndate: now\r\n\r\n"
        );
        assert_eq!(
            head(200, &[("content-length", "9")], Empty, Method::HEAD),
            "HTTP/1.1 200 OK\r\ncontent-length: 9\r\ndate: now\r\n\r\n"
        );
        assert_eq!(
            head(204, &[], Known(3), Method::GET),
            "HTTP/1.1 204 No Content\r\ndate: now\r\n\r\n"
        );
        assert_eq!(
            head(299, &[("date", "then")], Unknown, Method::GET),
            "HTTP/1.1 299 <none>\r\ndate: then\r\ntransfer-encoding: chunked\r\n\r\n"
        );
        assert_eq!(
            head(
                200,
                &[
                    ("connection", "a"),
                    ("x", "1"),
                    ("connection", "b"),
                    ("x", "2"),
                    ("transfer-encoding", "gzip")
                ],
                Unknown,
                Method::GET
            ),
            "HTTP/1.1 200 OK\r\nconnection: a, b\r\nx: 1\r\nx: 2\r\ntransfer-encoding: gzip, chunked\r\ndate: now\r\n\r\n"
        );
    }

    #[test]
    fn last_and_refused_responses() {
        let (_, encoder) = written(
            parts(200, &[("connection", "close")]),
            BodySize::Known(1),
            true,
            Method::GET,
        );
        assert!(encoder.unwrap().is_last());
        let mut old = parts(200, &[]);
        old.version = Version::HTTP_10;
        let (text, encoder) = written(old, BodySize::Unknown, true, Method::GET);
        assert_eq!(
            (text.as_str(), encoder.unwrap().is_last()),
            ("HTTP/1.0 200 OK\r\ndate: now\r\n\r\n", true)
        );
        let (text, encoder) = written(parts(103, &[]), BodySize::Empty, true, Method::GET);
        assert!(text.starts_with("HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\n"));
        assert_eq!(encoder.unwrap_err(), EncodeError::UnsupportedStatus);
        let both = [("content-length", "1"), ("transfer-encoding", "chunked")];
        let (text, encoder) = written(parts(200, &both), BodySize::Unknown, true, Method::GET);
        assert_eq!(
            (text.as_str(), encoder.unwrap_err()),
            ("", EncodeError::Header)
        );
    }

    #[test]
    fn bodies() {
        let mut out: Vec<u8> = Vec::new();
        let mut encoder = Encoder::new(Kind::Length(4));
        encoder.encode(b"abc", &mut out);
        assert_eq!(encoder.end(&mut out), Err(1));
        encoder.encode(b"def", &mut out);
        assert!(encoder.is_end() && out == b"abcd");
        out.clear();
        let mut encoder = Encoder::new(Kind::Chunked(Some(vec![header::EXPIRES, header::HOST])));
        encoder.encode(&[b'x'; 26], &mut out);
        assert!(out.starts_with(b"1A\r\nxx") && out.ends_with(b"xx\r\n"));
        out.clear();
        let mut trailers = HeaderMap::new();
        trailers.insert(header::HOST, HeaderValue::from_static("no"));
        assert!(!encoder.end_with_trailers(trailers.clone(), &mut out) && out.is_empty());
        trailers.insert(header::EXPIRES, HeaderValue::from_static("yes"));
        assert!(encoder.end_with_trailers(trailers, &mut out));
        assert_eq!(out, b"0\r\nexpires: yes\r\n\r\n");
        out.clear();
        assert_eq!(encoder.end(&mut out), Ok(()));
        assert_eq!(out, b"0\r\n\r\n");
    }

    #[test]
    fn requests() {
        let head = |method: &str, headers: &[(&'static str, &'static str)], body| {
            let mut request = Request::builder().method(method).uri("/a?b");
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            let mut parts = request.body(()).unwrap().into_parts().0;
            let mut out: Vec<u8> = Vec::new();
            let encoder = encode_request(&mut parts, body, &mut out);
            (String::from_utf8(out).unwrap(), encoder.kind)
        };
        use BodySize::{Empty, Known, Unknown};
        assert_eq!(
            head("GET", &[], Empty),
            ("GET /a?b HTTP/1.1\r\n\r\n".to_string(), Kind::Length(0))
        );
        assert_eq!(
            head("POST", &[], Known(0)).0,
            "POST /a?b HTTP/1.1\r\ncontent-length: 0\r\n\r\n"
        );
        assert_eq!(
            head("POST", &[], Unknown),
            (
                "POST /a?b HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n".to_string(),
                Kind::Chunked(None)
            )
        );
        assert_eq!(head("GET", &[], Unknown).1, Kind::Length(0));
        assert_eq!(
            head("PUT", &[("content-length", "7")], Unknown).1,
            Kind::Length(7)
        );
        let both = [("content-length", "7"), ("transfer-encoding", "gzip")];
        assert_eq!(
            head("PUT", &both, Known(7)).0,
            "PUT /a?b HTTP/1.1\r\ntransfer-encoding: gzip, chunked\r\n\r\n"
        );
    }
}
