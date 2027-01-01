//! How the end of a message's body is found. This is `src/h1/framing.rt` without its contracts, for cargo. `oracle/tests/twin.rs` compares the two.

use std::fmt;

use crate::header::{CONTENT_LENGTH, HeaderMap, HeaderValue};
use crate::status::StatusCode;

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

/// The longest header name.
const MAX_NAME: usize = 65535;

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

/// A header field as it came, without the blanks around its value.
pub(super) struct RawHeader<'a> {
    pub(super) name: &'a [u8],
    pub(super) value: &'a [u8],
}

/// What a request's header fields say about the rest of the message.
pub(super) struct RequestFields {
    length: Option<u64>,
    /// Whether there was a `content-length`, even one that doesn't count.
    has_length: bool,
    /// Whether the last `transfer-encoding` ends in chunked, if there was one.
    coding: Option<bool>,
    closes: bool,
    keeps: bool,
    pub(super) expects_continue: bool,
    pub(super) upgrades: bool,
}

impl RequestFields {
    /// Goes over the fields, in their order.
    pub(super) fn read(fields: &[RawHeader<'_>], is_http_11: bool) -> Result<RequestFields, ParseError> {
        let mut all = RequestFields {
            length: None,
            has_length: false,
            coding: None,
            closes: false,
            keeps: false,
            expects_continue: false,
            upgrades: false,
        };
        let mut rest = fields;
        while !rest.is_empty() {
            all.take(&rest[0], is_http_11)?;
            rest = &rest[1..];
        }
        Ok(all)
    }

    fn take(&mut self, field: &RawHeader<'_>, is_http_11: bool) -> Result<(), ParseError> {
        if field.name.len() > MAX_NAME {
            return Err(ParseError::TooLarge);
        }
        if is_same(b"transfer-encoding", field.name) {
            if !is_http_11 {
                return Err(ParseError::TransferEncodingUnexpected);
            }
            self.coding = Some(ends_chunked(field.value));
            // A length before it doesn't count any more.
            self.length = None;
            return Ok(());
        }
        if is_same(b"content-length", field.name) {
            self.has_length = true;
            // One after a transfer-encoding doesn't count.
            if self.coding.is_some() {
                return Ok(());
            }
            return match (self.length, parse_length(field.value)) {
                (_, None) => Err(ParseError::ContentLengthInvalid),
                (Some(known), Some(found)) => {
                    if known == found { Ok(()) } else { Err(ParseError::ContentLengthInvalid) }
                }
                (None, Some(found)) => {
                    if found > MAX_LENGTH {
                        return Err(ParseError::TooLarge);
                    }
                    self.length = Some(found);
                    Ok(())
                }
            };
        }
        if is_same(b"connection", field.name) {
            if contains_option(field.value, b"close") {
                self.closes = true;
            }
            if contains_option(field.value, b"keep-alive") {
                self.keeps = true;
            }
        } else if is_same(b"expect", field.name) {
            self.expects_continue = is_same(b"100-continue", field.value);
        } else if is_same(b"upgrade", field.name) {
            self.upgrades = true;
        }
        Ok(())
    }

    pub(super) fn framing(&self) -> Result<Framing, ParseError> {
        match self.coding {
            Some(true) => Ok(Framing::Chunked),
            Some(false) => Err(ParseError::TransferEncodingInvalid),
            None => Ok(Framing::Length(self.length.unwrap_or(0))),
        }
    }

    /// Whether a length counts, so that the first `content-length` stays in the head. The others go.
    pub(super) fn keeps_length(&self) -> bool {
        self.length.is_some()
    }

    /// Whether another request may follow on the connection.
    pub(super) fn keep_alive(&self, is_http_11: bool) -> bool {
        !self.closes && (is_http_11 || self.keeps) && !(self.has_length && self.coding.is_some())
    }
}

/// What a response's header fields say about the rest of the message.
pub(super) struct AnswerFields {
    /// What all lengths agree on, if there are any. `Some(None)` if they don't, or one is no number.
    length: Option<Option<u64>>,
    /// Whether the last `transfer-encoding` ends in chunked, if there was one.
    coding: Option<bool>,
    closes: bool,
    keeps: bool,
}

impl AnswerFields {
    /// Goes over the fields, in their order.
    pub(super) fn read(fields: &[RawHeader<'_>]) -> AnswerFields {
        let mut all = AnswerFields { length: None, coding: None, closes: false, keeps: false };
        let mut rest = fields;
        while !rest.is_empty() {
            all.take(&rest[0]);
            rest = &rest[1..];
        }
        all
    }

    fn take(&mut self, field: &RawHeader<'_>) {
        if is_same(b"transfer-encoding", field.name) {
            self.coding = Some(ends_chunked(field.value));
        } else if is_same(b"content-length", field.name) {
            self.length = line_agrees(self.length, field.value);
        } else if is_same(b"connection", field.name) {
            if contains_option(field.value, b"close") {
                self.closes = true;
            }
            if contains_option(field.value, b"keep-alive") {
                self.keeps = true;
            }
        }
    }

    pub(super) fn framing(&self, is_http_11: bool) -> Result<Framing, ParseError> {
        if let Some(is_chunked) = self.coding {
            if !is_http_11 {
                return Err(ParseError::TransferEncodingUnexpected);
            }
            return Ok(if is_chunked { Framing::Chunked } else { Framing::UntilClose });
        }
        match self.length {
            Some(Some(length)) => {
                if length > MAX_LENGTH { Err(ParseError::TooLarge) } else { Ok(Framing::Length(length)) }
            }
            Some(None) => Err(ParseError::ContentLengthInvalid),
            None => Ok(Framing::UntilClose),
        }
    }

    /// Whether the transfer-encoding decides, so that no `content-length` stays in the head.
    pub(super) fn has_coding(&self) -> bool {
        self.coding.is_some()
    }

    /// Whether another request may follow on the connection.
    pub(super) fn keep_alive(&self, is_http_11: bool) -> bool {
        !self.closes && (is_http_11 || self.keeps)
    }
}

// --- lengths ---------------------------------------------------------------------------------

/// Digits and nothing else.
pub fn parse_length(digits: &[u8]) -> Option<u64> {
    if digits.is_empty() {
        return None;
    }
    let mut length = 0u64;
    let mut rest = digits;
    while !rest.is_empty() {
        let byte = rest[0];
        if byte < b'0' || byte > b'9' {
            return None;
        }
        let digit = (byte - b'0') as u64;
        if length > (u64::MAX - digit) / 10 {
            return None;
        }
        length = length * 10 + digit;
        rest = &rest[1..];
    }
    Some(length)
}

/// What the lengths before this one and this one agree on. See `AnswerFields::length`.
fn agrees(known: Option<Option<u64>>, found: Option<u64>) -> Option<Option<u64>> {
    match (known, found) {
        (None, _) => Some(found),
        (Some(Some(known)), Some(found)) if known == found => Some(Some(known)),
        _ => Some(None),
    }
}

/// The same for all numbers of one value.
fn line_agrees(known: Option<Option<u64>>, value: &[u8]) -> Option<Option<u64>> {
    if !is_text(value) {
        return Some(None);
    }
    let mut known = known;
    let mut left = Some(value);
    while let Some(rest) = left {
        let (part, more) = cut(rest);
        known = agrees(known, parse_length(trim(part)));
        left = more;
    }
    known
}

/// The length that all `content-length` headers agree on. None if there is none, if one isn't a
/// number or if two differ.
pub fn content_length(headers: &HeaderMap) -> Option<u64> {
    let mut length: Option<Option<u64>> = None;
    for value in headers.get_all(CONTENT_LENGTH) {
        length = line_agrees(length, value.as_bytes());
    }
    length.unwrap_or(None)
}

// --- options ---------------------------------------------------------------------------------

/// Whether one of a header's comma-separated options is `option`, in any case.
pub fn has_option(value: &HeaderValue, option: &str) -> bool {
    contains_option(value.as_bytes(), option.as_bytes())
}

/// Whether `chunked` is the last of a `transfer-encoding` header's codings.
pub fn is_chunked(value: &HeaderValue) -> bool {
    ends_chunked(value.as_bytes())
}

fn contains_option(value: &[u8], option: &[u8]) -> bool {
    if !is_text(value) {
        return false;
    }
    let mut left = Some(value);
    while let Some(rest) = left {
        let (part, more) = cut(rest);
        if is_same(option, trim(part)) {
            return true;
        }
        left = more;
    }
    false
}

fn ends_chunked(value: &[u8]) -> bool {
    if !is_text(value) {
        return false;
    }
    let mut last = value;
    let mut left = Some(value);
    while let Some(rest) = left {
        let (part, more) = cut(rest);
        last = part;
        left = more;
    }
    is_same(b"chunked", trim(last))
}

/// What is before the first comma, and what is after it, if there is one.
fn cut(text: &[u8]) -> (&[u8], Option<&[u8]>) {
    let mut at = 0;
    while at < text.len() {
        if text[at] == b',' {
            return (&text[..at], Some(&text[at + 1..]));
        }
        at += 1;
    }
    (text, None)
}

/// Whether it is all visible ASCII, blanks and tabs.
fn is_text(value: &[u8]) -> bool {
    let mut rest = value;
    while !rest.is_empty() {
        if !(rest[0] >= b' ' && rest[0] < 0x7f || rest[0] == b'\t') {
            return false;
        }
        rest = &rest[1..];
    }
    true
}

/// Whether they are the same in any case.
fn is_same(word: &[u8], text: &[u8]) -> bool {
    if word.len() != text.len() {
        return false;
    }
    let (mut word, mut text) = (word, text);
    while !word.is_empty() && !text.is_empty() {
        if lower(word[0]) != lower(text[0]) {
            return false;
        }
        word = &word[1..];
        text = &text[1..];
    }
    true
}

fn lower(byte: u8) -> u8 {
    if byte >= b'A' && byte <= b'Z' { byte + 32 } else { byte }
}

fn is_blank(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

/// Without the blanks around it.
fn trim(text: &[u8]) -> &[u8] {
    let mut rest = text;
    while !rest.is_empty() && is_blank(rest[0]) {
        rest = &rest[1..];
    }
    trim_end(rest)
}

pub(super) fn trim_end(text: &[u8]) -> &[u8] {
    let mut end = text.len();
    while end > 0 && is_blank(text[end - 1]) {
        end -= 1;
    }
    &text[..end]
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
