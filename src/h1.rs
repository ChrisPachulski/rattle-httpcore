//! HTTP/1.1 messages in byte buffers, with the decisions of hyper 1.10 and httparse 1.10.
//!
//! Nothing here reads or writes a socket. Whoever does keeps a [`ReadBuffer`] of what came in and a
//! `Vec<u8>` of what goes out, and uses these in turn:
//!
//! - [`HeadReader`] takes the head of a request or a response off the buffer once it is complete.
//!   The head says how its body is delimited, whether the connection can be kept, and whether the
//!   client waits for `100 Continue`.
//! - [`Decoder`] takes the body off the buffer piece by piece.
//! - [`encode_response`] and [`encode_request`] write a head and give the [`Encoder`] that writes
//!   its body.
//!
//! ```
//! use rattle_httpcore::h1::{Decoded, Decoder, HeadReader, ReadBuffer};
//!
//! let mut buffer = ReadBuffer::new();
//! let mut heads = HeadReader::new();
//! buffer.extend_from_slice(b"POST /a HTTP/1.1\r\nhost: x\r\ncontent-le");
//! assert!(heads.request(&mut buffer).unwrap().is_none());
//! buffer.extend_from_slice(b"ngth: 2\r\n\r\nhi");
//! let head = heads.request(&mut buffer).unwrap().unwrap();
//! assert_eq!(head.parts.uri.path(), "/a");
//! let mut body = Decoder::new(head.framing);
//! assert!(matches!(body.decode(&mut buffer, false), Ok(Decoded::Data(data)) if data == "hi"));
//! assert!(body.is_end());
//! ```

mod buffer;
mod decode;
mod encode;
mod parse;

pub use buffer::ReadBuffer;
pub use decode::{BodyError, Decoded, Decoder};
pub use encode::{BodySize, EncodeError, Encoder, encode_request, encode_response};
pub use parse::{Framing, HeadReader, ParseError, RequestHead, ResponseHead};

use crate::header::{HeaderMap, HeaderValue};

/// What a client starts with that speaks HTTP/2 without asking.
pub const H2_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

/// What a server sends once it wants the body of a client that waits for this.
pub const CONTINUE: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";

/// The most headers that a message may have, and trailers.
pub const MAX_HEADERS: usize = 100;

/// A message's head may not be longer than this. It is refused only when that much was read.
pub const MAX_HEAD_SIZE: usize = 8192 + 4096 * 100;

/// Whether one of a header's comma-separated options is `option`, in any case.
pub fn has_option(value: &HeaderValue, option: &str) -> bool {
    match value.to_str() {
        Ok(text) => text
            .split(',')
            .any(|part| part.trim().eq_ignore_ascii_case(option)),
        Err(_) => false,
    }
}

/// Whether `chunked` is the last of a `transfer-encoding` header's codings.
pub fn is_chunked(value: &HeaderValue) -> bool {
    match value.to_str() {
        Ok(text) => {
            let last = match text.rfind(',') {
                Some(at) => &text[at + 1..],
                None => text,
            };
            last.trim().eq_ignore_ascii_case("chunked")
        }
        Err(_) => false,
    }
}

/// Digits and nothing else.
pub fn parse_length(digits: &[u8]) -> Option<u64> {
    if digits.is_empty() {
        return None;
    }
    let mut length = 0u64;
    for digit in digits {
        if !digit.is_ascii_digit() {
            return None;
        }
        length = length
            .checked_mul(10)?
            .checked_add((*digit - b'0') as u64)?;
    }
    Some(length)
}

/// The length that all `content-length` headers agree on. None if there is none, if one isn't a
/// number or if two differ.
pub fn content_length(headers: &HeaderMap) -> Option<u64> {
    let mut length: Option<u64> = None;
    for value in headers.get_all(crate::header::CONTENT_LENGTH) {
        for part in value.to_str().ok()?.split(',') {
            let found = parse_length(part.trim().as_bytes())?;
            if length.is_some_and(|known| known != found) {
                return None;
            }
            length = Some(found);
        }
    }
    length
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_and_lengths() {
        let value = HeaderValue::from_static("Upgrade, CLOSE");
        assert!(has_option(&value, "close") && !has_option(&value, "clo"));
        assert!(is_chunked(&HeaderValue::from_static("gzip, Chunked ")));
        assert!(!is_chunked(&HeaderValue::from_static("chunked, gzip")));
        assert_eq!(parse_length(b"18446744073709551615"), Some(u64::MAX));
        assert_eq!(parse_length(b"18446744073709551616"), None);
        assert_eq!(
            (parse_length(b""), parse_length(b"+1"), parse_length(b"1 ")),
            (None, None, None)
        );
        let mut headers = HeaderMap::new();
        assert_eq!(content_length(&headers), None);
        headers.append("content-length", HeaderValue::from_static("5, 5"));
        headers.append("content-length", HeaderValue::from_static("5"));
        assert_eq!(content_length(&headers), Some(5));
        headers.append("content-length", HeaderValue::from_static("6"));
        assert_eq!(content_length(&headers), None);
    }
}
