use std::fmt;
use std::io;

use super::parse::parse_trailers;
use super::{Framing, MAX_HEADERS, ReadBuffer};
use crate::bytes::Bytes;
use crate::header::HeaderMap;

/// How many bytes of chunk extensions a body may have.
const MAX_EXTENSIONS: u64 = 16 * 1024;

/// How long the trailers may be.
const MAX_TRAILERS: usize = 16 * 1024;

/// Takes a message's body off a buffer.
#[derive(Debug, Clone)]
pub struct Decoder(Kind);

#[derive(Debug, Clone)]
enum Kind {
    /// So many bytes are left.
    Length(u64),
    Chunked(Chunks),
    /// Whether the end was seen.
    UntilClose(bool),
}

#[derive(Debug, Clone)]
struct Chunks {
    state: State,
    /// What is left of the chunk, or its size while that is read.
    left: u64,
    extensions: u64,
    trailers: Vec<u8>,
    trailer_count: usize,
}

/// What comes next in a chunked body.
#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Start,
    Size,
    SpaceAfterSize,
    Extension,
    SizeLf,
    Data,
    DataCr,
    DataLf,
    Trailer,
    TrailerLf,
    EndCr,
    EndLf,
    End,
}

/// What `Decoder::decode` found.
#[derive(Debug)]
pub enum Decoded {
    /// Never empty.
    Data(Bytes),
    /// The body ended with these.
    Trailers(HeaderMap),
    End,
    /// The buffer is empty. Read more, and say so if there is no more.
    NeedsMore,
}

/// Why a body is cut short or malformed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyError {
    pub kind: io::ErrorKind,
    message: &'static str,
}

impl fmt::Display for BodyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for BodyError {}

impl From<BodyError> for io::Error {
    fn from(e: BodyError) -> io::Error {
        io::Error::new(e.kind, e)
    }
}

const fn cut(message: &'static str) -> BodyError {
    BodyError {
        kind: io::ErrorKind::UnexpectedEof,
        message,
    }
}

const fn malformed(message: &'static str) -> BodyError {
    BodyError {
        kind: io::ErrorKind::InvalidInput,
        message,
    }
}

const fn too_much(message: &'static str) -> BodyError {
    BodyError {
        kind: io::ErrorKind::InvalidData,
        message,
    }
}

const CUT_BODY: BodyError = cut("end of file before message length reached");

impl Decoder {
    pub fn new(framing: Framing) -> Decoder {
        Decoder(match framing {
            Framing::Length(length) => Kind::Length(length),
            Framing::Chunked => Kind::Chunked(Chunks {
                state: State::Start,
                left: 0,
                extensions: 0,
                trailers: Vec::new(),
                trailer_count: 0,
            }),
            Framing::UntilClose => Kind::UntilClose(false),
        })
    }

    /// Whether the whole body was taken, so that the next message starts in the buffer.
    pub fn is_end(&self) -> bool {
        match &self.0 {
            Kind::Length(left) => *left == 0,
            Kind::Chunked(chunks) => chunks.state == State::End,
            Kind::UntilClose(is_end) => *is_end,
        }
    }

    /// The next piece. `is_closed` says that nothing will be added to the buffer any more.
    pub fn decode(
        &mut self,
        buffer: &mut ReadBuffer,
        is_closed: bool,
    ) -> Result<Decoded, BodyError> {
        match &mut self.0 {
            Kind::Length(0) => Ok(Decoded::End),
            Kind::Length(left) => {
                if buffer.is_empty() {
                    return if is_closed {
                        Err(CUT_BODY)
                    } else {
                        Ok(Decoded::NeedsMore)
                    };
                }
                let data = buffer.take(usize::try_from(*left).unwrap_or(usize::MAX));
                *left -= data.len() as u64;
                Ok(Decoded::Data(data))
            }
            Kind::Chunked(chunks) => chunks.decode(buffer, is_closed),
            Kind::UntilClose(true) => Ok(Decoded::End),
            Kind::UntilClose(is_end) => {
                if !buffer.is_empty() {
                    return Ok(Decoded::Data(buffer.take(usize::MAX)));
                }
                if !is_closed {
                    return Ok(Decoded::NeedsMore);
                }
                *is_end = true;
                Ok(Decoded::End)
            }
        }
    }
}

impl Chunks {
    fn decode(&mut self, buffer: &mut ReadBuffer, is_closed: bool) -> Result<Decoded, BodyError> {
        loop {
            if self.state == State::End {
                return Ok(Decoded::End);
            }
            if self.state == State::Data {
                if buffer.is_empty() {
                    return if is_closed {
                        Err(CUT_BODY)
                    } else {
                        Ok(Decoded::NeedsMore)
                    };
                }
                let data = buffer.take(usize::try_from(self.left).unwrap_or(usize::MAX));
                self.left -= data.len() as u64;
                if self.left == 0 {
                    self.state = State::DataCr;
                }
                return Ok(Decoded::Data(data));
            }
            let Some(byte) = buffer.next() else {
                return if is_closed {
                    Err(cut("unexpected EOF during chunk size line"))
                } else {
                    Ok(Decoded::NeedsMore)
                };
            };
            self.state = self.step(byte)?;
            if self.state == State::End && !self.trailers.is_empty() {
                return self.finish_trailers();
            }
        }
    }

    fn step(&mut self, byte: u8) -> Result<State, BodyError> {
        match self.state {
            State::Start => match digit(byte) {
                Some(digit) => self.add_digit(digit),
                None => Err(malformed("Invalid chunk size line: missing size digit")),
            },
            State::Size => match (byte, digit(byte)) {
                (_, Some(digit)) => self.add_digit(digit),
                (b' ' | b'\t', _) => Ok(State::SpaceAfterSize),
                (b';', _) => Ok(State::Extension),
                (b'\r', _) => Ok(State::SizeLf),
                _ => Err(malformed("Invalid chunk size line: Invalid Size")),
            },
            State::SpaceAfterSize => match byte {
                b' ' | b'\t' => Ok(State::SpaceAfterSize),
                b';' => Ok(State::Extension),
                b'\r' => Ok(State::SizeLf),
                _ => Err(malformed("Invalid chunk size linear white space")),
            },
            State::Extension => match byte {
                b'\r' => Ok(State::SizeLf),
                b'\n' => Err(too_much("invalid chunk extension contains newline")),
                _ => {
                    self.extensions += 1;
                    if self.extensions >= MAX_EXTENSIONS {
                        return Err(too_much("chunk extensions over limit"));
                    }
                    Ok(State::Extension)
                }
            },
            State::SizeLf => match byte {
                b'\n' if self.left == 0 => Ok(State::EndCr),
                b'\n' => Ok(State::Data),
                _ => Err(malformed("Invalid chunk size LF")),
            },
            State::DataCr => match byte {
                b'\r' => Ok(State::DataLf),
                _ => Err(malformed("Invalid chunk body CR")),
            },
            State::DataLf => match byte {
                b'\n' => Ok(State::Start),
                _ => Err(malformed("Invalid chunk body LF")),
            },
            State::Trailer => {
                self.add_trailer_byte(byte)?;
                Ok(if byte == b'\r' {
                    State::TrailerLf
                } else {
                    State::Trailer
                })
            }
            State::TrailerLf => {
                if byte != b'\n' {
                    return Err(malformed("Invalid trailer end LF"));
                }
                if self.trailer_count >= MAX_HEADERS {
                    return Err(too_much("chunk trailers count overflow"));
                }
                self.trailer_count += 1;
                self.add_trailer_byte(byte)?;
                Ok(State::EndCr)
            }
            State::EndCr => {
                // The first byte of the trailers can't go over the limit.
                if byte == b'\r' {
                    if !self.trailers.is_empty() {
                        self.add_trailer_byte(byte)?;
                    }
                    return Ok(State::EndLf);
                }
                self.add_trailer_byte(byte)?;
                Ok(State::Trailer)
            }
            State::EndLf => {
                if byte != b'\n' {
                    return Err(malformed("Invalid chunk end LF"));
                }
                if !self.trailers.is_empty() {
                    self.add_trailer_byte(byte)?;
                }
                Ok(State::End)
            }
            State::Data | State::End => Ok(self.state),
        }
    }

    fn add_digit(&mut self, digit: u8) -> Result<State, BodyError> {
        match self
            .left
            .checked_mul(16)
            .and_then(|size| size.checked_add(digit as u64))
        {
            Some(size) => {
                self.left = size;
                Ok(State::Size)
            }
            None => Err(too_much("invalid chunk size: overflow")),
        }
    }

    fn add_trailer_byte(&mut self, byte: u8) -> Result<(), BodyError> {
        self.trailers.push(byte);
        if self.trailers.len() >= MAX_TRAILERS {
            return Err(too_much("chunk trailers bytes over limit"));
        }
        Ok(())
    }

    fn finish_trailers(&mut self) -> Result<Decoded, BodyError> {
        if self.trailer_count >= MAX_HEADERS {
            return Err(too_much("chunk trailers count overflow"));
        }
        let raw = std::mem::take(&mut self.trailers);
        match parse_trailers(raw.as_slice(), self.trailer_count) {
            Some(trailers) => Ok(Decoded::Trailers(trailers)),
            None => Err(malformed("invalid trailers")),
        }
    }
}

fn digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The data, the trailers and what is left, or the error's text. In steps of `step` bytes.
    fn decode(
        framing: Framing,
        text: &[u8],
        step: usize,
    ) -> Result<(String, usize, String), String> {
        let mut decoder = Decoder::new(framing);
        let mut buffer = ReadBuffer::new();
        let mut rest = text;
        let mut data = String::new();
        let mut trailers = 0;
        loop {
            match decoder.decode(&mut buffer, rest.is_empty()) {
                Ok(Decoded::Data(piece)) => {
                    assert!(!piece.is_empty());
                    data.push_str(std::str::from_utf8(&piece).unwrap());
                }
                Ok(Decoded::Trailers(map)) => trailers = map.len(),
                Ok(Decoded::End) => break,
                Ok(Decoded::NeedsMore) => {
                    let (now, later) = rest.split_at(rest.len().min(step));
                    buffer.extend_from_slice(now);
                    rest = later;
                }
                Err(e) => return Err(e.to_string()),
            }
        }
        assert!(decoder.is_end());
        let mut left = buffer.as_slice().to_vec();
        left.extend_from_slice(rest);
        Ok((data, trailers, String::from_utf8(left).unwrap()))
    }

    fn all_steps(framing: Framing, text: &str) -> Result<(String, usize, String), String> {
        let whole = decode(framing, text.as_bytes(), usize::MAX);
        for step in 1..8 {
            assert_eq!(decode(framing, text.as_bytes(), step), whole);
        }
        whole
    }

    fn ok(data: &str, trailers: usize, left: &str) -> Result<(String, usize, String), String> {
        Ok((data.to_string(), trailers, left.to_string()))
    }

    #[test]
    fn lengths() {
        assert_eq!(all_steps(Framing::Length(3), "abcdef"), ok("abc", 0, "def"));
        assert_eq!(all_steps(Framing::Length(0), "abc"), ok("", 0, "abc"));
        assert_eq!(all_steps(Framing::UntilClose, "abc"), ok("abc", 0, ""));
        let why = all_steps(Framing::Length(4), "abc").unwrap_err();
        assert_eq!(why, "end of file before message length reached");
    }

    #[test]
    fn chunks() {
        let chunked = |text: &str| all_steps(Framing::Chunked, text);
        assert_eq!(
            chunked("3\r\nabc\r\n0A ;x=y\r\n0123456789\r\n0\r\n\r\nGET"),
            ok("abc0123456789", 0, "GET")
        );
        assert_eq!(
            chunked("1\r\na\r\n0\r\nb: c\r\nd: e\r\n\r\n"),
            ok("a", 2, "")
        );
        for (text, why) in [
            ("", "unexpected EOF during chunk size line"),
            ("\r\n", "Invalid chunk size line: missing size digit"),
            ("1g\r\n", "Invalid chunk size line: Invalid Size"),
            ("1 1\r\n", "Invalid chunk size linear white space"),
            ("1;a\nb\r\n", "invalid chunk extension contains newline"),
            ("1\ra", "Invalid chunk size LF"),
            ("1\r\nab", "Invalid chunk body CR"),
            ("1\r\na\rb", "Invalid chunk body LF"),
            ("2\r\na", "end of file before message length reached"),
            ("11111111111111111\r\n", "invalid chunk size: overflow"),
            ("0\r\na: b\rc", "Invalid trailer end LF"),
            ("0\r\n\ra", "Invalid chunk end LF"),
            ("0\r\na b\r\n\r\n", "invalid trailers"),
        ] {
            assert_eq!(chunked(text), Err(why.to_string()), "{text:?}");
        }
    }

    #[test]
    fn limits_of_chunks() {
        let text = format!(
            "1;{}\r\na\r\n0\r\n\r\n",
            "x".repeat(MAX_EXTENSIONS as usize - 1)
        );
        assert!(decode(Framing::Chunked, text.as_bytes(), 4096).is_ok());
        let text = text.replace(";", ";x");
        assert!(decode(Framing::Chunked, text.as_bytes(), 4096).is_err());
        let text = |count: usize| format!("0\r\n{}\r\n", "a: b\r\n".repeat(count));
        assert!(decode(Framing::Chunked, text(MAX_HEADERS - 1).as_bytes(), 4096).is_ok());
        assert!(decode(Framing::Chunked, text(MAX_HEADERS).as_bytes(), 4096).is_err());
        let text = format!("0\r\na: {}\r\n\r\n", "x".repeat(MAX_TRAILERS));
        assert!(decode(Framing::Chunked, text.as_bytes(), 4096).is_err());
    }
}
