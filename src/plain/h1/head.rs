//! The head of a message as its bytes have it. This is `src/h1/head.rt` without its contracts, for cargo. `oracle/tests/twin.rs` compares the two.

use super::ParseError;
use super::framing::{RawHeader, trim_end};
use crate::header::is_valid_value_byte;
use crate::token::is_token;

/// A step that found no error, but needs more bytes to go on.
pub(super) struct Partial;

/// `Err(Ok(Partial))` is no error yet, so that `?` passes both on.
pub(super) type Step<T> = Result<T, Result<Partial, ParseError>>;

/// What a word is made of.
#[derive(Clone, Copy)]
enum Class {
    Token,
    Target,
    Value,
    Blank,
}

fn is_in(class: Class, byte: u8) -> bool {
    match class {
        Class::Token => is_token(byte),
        Class::Target => byte > b' ' && byte != 0x7f,
        Class::Value => is_valid_value_byte(byte),
        Class::Blank => byte == b' ' || byte == b'\t',
    }
}

/// The bytes at the start that are of a class, and what follows.
fn span(class: Class, text: &[u8]) -> (&[u8], &[u8]) {
    let mut at = 0;
    while at < text.len() && is_in(class, text[at]) {
        at += 1;
    }
    (&text[..at], &text[at..])
}

/// One or more bytes of a class, and a space. Gives the bytes and what follows the space.
fn word(class: Class, or: ParseError, text: &[u8]) -> Step<(&[u8], &[u8])> {
    let (found, rest) = span(class, text);
    if rest.is_empty() {
        return Err(Ok(Partial));
    }
    if rest[0] != b' ' || found.is_empty() {
        return Err(Err(or));
    }
    Ok((found, &rest[1..]))
}

/// What follows the line break that is next.
fn line_end(or: ParseError, text: &[u8]) -> Step<&[u8]> {
    if text.is_empty() {
        return Err(Ok(Partial));
    }
    if text[0] == b'\n' {
        return Ok(&text[1..]);
    }
    if text[0] != b'\r' {
        return Err(Err(or));
    }
    if text.len() == 1 {
        return Err(Ok(Partial));
    }
    if text[1] != b'\n' {
        return Err(Err(or));
    }
    Ok(&text[2..])
}

fn skip_lines(text: &[u8]) -> Step<&[u8]> {
    let mut rest = text;
    while !rest.is_empty() && (rest[0] == b'\n' || rest[0] == b'\r') {
        rest = line_end(ParseError::Header, rest)?;
    }
    if rest.is_empty() {
        return Err(Ok(Partial));
    }
    Ok(rest)
}

/// Whether they are the same as far as both go.
fn agree(one: &[u8], two: &[u8]) -> bool {
    let (mut one, mut two) = (one, two);
    while !one.is_empty() && !two.is_empty() {
        if one[0] != two[0] {
            return false;
        }
        one = &one[1..];
        two = &two[1..];
    }
    true
}

/// Whether it is HTTP/1.1, and not HTTP/1.0, and what follows.
fn version(text: &[u8]) -> Step<(bool, &[u8])> {
    if text.len() < 8 {
        return Err(if agree(text, b"HTTP/1.") { Ok(Partial) } else { Err(ParseError::Version) });
    }
    if agree(text, b"HTTP/1.1") {
        return Ok((true, &text[8..]));
    }
    if agree(text, b"HTTP/1.0") {
        return Ok((false, &text[8..]));
    }
    Err(Err(ParseError::Version))
}

fn field_line(text: &[u8]) -> Step<(RawHeader<'_>, &[u8])> {
    let (name, rest) = span(Class::Token, text);
    if rest.is_empty() {
        return Err(Ok(Partial));
    }
    if rest[0] != b':' {
        return Err(Err(ParseError::Header));
    }
    let (_, rest) = span(Class::Blank, &rest[1..]);
    let (value, rest) = span(Class::Value, rest);
    let rest = line_end(ParseError::Header, rest)?;
    Ok((RawHeader { name, value: trim_end(value) }, rest))
}

/// Up to `most` header fields and the empty line after them, and what follows.
pub(super) fn fields(most: usize, text: &[u8]) -> Step<(Vec<RawHeader<'_>>, &[u8])> {
    let mut all: Vec<RawHeader<'_>> = Vec::with_capacity(most.min(16));
    let mut rest = text;
    loop {
        if rest.is_empty() {
            return Err(Ok(Partial));
        }
        let first = rest[0];
        if first == b'\r' || first == b'\n' {
            let rest = line_end(ParseError::Header, rest)?;
            return Ok((all, rest));
        }
        if !is_token(first) {
            return Err(Err(ParseError::Header));
        }
        let (field, after) = field_line(rest)?;
        if all.len() >= most {
            return Err(Err(ParseError::TooLarge));
        }
        all.push(field);
        rest = after;
    }
}

/// A request's first line.
pub(super) struct RawLine<'a> {
    pub(super) method: &'a [u8],
    pub(super) target: &'a [u8],
    pub(super) is_http_11: bool,
    /// What comes after the line.
    rest: &'a [u8],
}

pub(super) struct RawRequest<'a> {
    pub(super) line: RawLine<'a>,
    pub(super) headers: Vec<RawHeader<'a>>,
    /// What comes after the head.
    pub(super) rest: &'a [u8],
}

fn request_line(text: &[u8]) -> Step<RawLine<'_>> {
    let rest = skip_lines(text)?;
    let (method, rest) = word(Class::Token, ParseError::Method, rest)?;
    let (target, rest) = word(Class::Target, ParseError::Uri, rest)?;
    if std::str::from_utf8(target).is_err() {
        return Err(Err(ParseError::Uri));
    }
    let (is_http_11, rest) = version(rest)?;
    let rest = line_end(ParseError::Header, rest)?;
    Ok(RawLine { method, target, is_http_11, rest })
}

/// Besides what is stated it refuses a target that isn't UTF-8.
pub(super) fn request_head(most: usize, text: &[u8]) -> Step<RawRequest<'_>> {
    let line = request_line(text)?;
    let (headers, rest) = fields(most, line.rest)?;
    Ok(RawRequest { line, headers, rest })
}

pub(super) struct RawResponse<'a> {
    pub(super) is_http_11: bool,
    pub(super) status: &'a [u8],
    pub(super) reason: &'a [u8],
    pub(super) headers: Vec<RawHeader<'a>>,
    pub(super) rest: &'a [u8],
}

fn is_digit(byte: u8) -> bool {
    byte >= b'0' && byte <= b'9'
}

/// Three digits, and what follows.
fn status(text: &[u8]) -> Step<(&[u8], &[u8])> {
    if text.is_empty() {
        return Err(Ok(Partial));
    }
    if !is_digit(text[0]) {
        return Err(Err(ParseError::Status));
    }
    if text.len() == 1 {
        return Err(Ok(Partial));
    }
    if !is_digit(text[1]) {
        return Err(Err(ParseError::Status));
    }
    if text.len() == 2 {
        return Err(Ok(Partial));
    }
    if !is_digit(text[2]) {
        return Err(Err(ParseError::Status));
    }
    Ok((&text[..3], &text[3..]))
}

fn after_space(text: &[u8]) -> Step<&[u8]> {
    if text.is_empty() {
        return Err(Ok(Partial));
    }
    if text[0] != b' ' {
        return Err(Err(ParseError::Version));
    }
    Ok(&text[1..])
}

/// The words after the status, and what follows. They may be missing.
fn reason(text: &[u8]) -> (&[u8], &[u8]) {
    if text.is_empty() || text[0] != b' ' {
        return (&[], text);
    }
    span(Class::Value, &text[1..])
}

pub(super) fn response_head(most: usize, text: &[u8]) -> Step<RawResponse<'_>> {
    let rest = skip_lines(text)?;
    let (is_http_11, rest) = version(rest)?;
    let rest = after_space(rest)?;
    let (status, rest) = status(rest)?;
    let (reason, rest) = reason(rest);
    let rest = line_end(ParseError::Status, rest)?;
    let (headers, rest) = fields(most, rest)?;
    Ok(RawResponse { is_http_11, status, reason, headers, rest })
}
