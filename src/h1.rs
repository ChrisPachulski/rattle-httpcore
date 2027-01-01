//! HTTP/1.1 messages in byte buffers, with the decisions of hyper 1.13 and httparse 1.10.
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

#[cfg(all(target_os = "linux", target_env = ""))]
mod buffer;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/h1/buffer.rs"]
mod buffer;
#[cfg(all(target_os = "linux", target_env = ""))]
mod decode;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/h1/decode.rs"]
mod decode;
#[cfg(all(target_os = "linux", target_env = ""))]
mod chunk;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/h1/chunk.rs"]
mod chunk;
mod encode;
#[cfg(all(target_os = "linux", target_env = ""))]
mod framing;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/h1/framing.rs"]
mod framing;
#[cfg(all(target_os = "linux", target_env = ""))]
mod head;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/h1/head.rs"]
mod head;
mod parse;

pub use buffer::ReadBuffer;
pub use decode::{BodyError, Decoded, Decoder};
pub use encode::{BodySize, EncodeError, Encoder, encode_request, encode_response};
pub use framing::{Framing, ParseError, content_length, has_option, is_chunked, parse_length};
pub use parse::{HeadReader, RequestHead, ResponseHead};

/// What a client starts with that speaks HTTP/2 without asking.
pub const H2_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

/// What a server sends once it wants the body of a client that waits for this.
pub const CONTINUE: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";

/// The most headers that a message may have, and trailers.
pub const MAX_HEADERS: usize = 100;

/// A message's head may not be longer than this. It is refused only when that much was read.
pub const MAX_HEAD_SIZE: usize = 8192 + 4096 * 100;
