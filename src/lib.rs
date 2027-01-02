//! HTTP without dependencies and without I/O: a replacement for the `http` crate, for parts of
//! `bytes`, `http-body` and `http-body-util`, and for hyper's HTTP/1.1 message handling.
//!
//! - The types at the root ([`Request`], [`Response`], [`HeaderMap`], [`Uri`], ...) have the names,
//!   signatures and accept/reject decisions of `http` 1.4.
//! - [`body`] has the `Body` trait and the bodies and combinators over it.
//! - [`h1`] reads and writes HTTP/1.1 messages in byte buffers, as hyper 1.13 does. It never touches
//!   a socket, so a server and a client can both be built on it, on any runtime.
//! - [`date`] formats and parses the dates in headers.

pub mod body;
#[cfg(all(target_os = "linux", target_env = ""))]
mod bytes;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/bytes.rs"]
mod bytes;
mod convert;
pub mod date;
mod error;
mod extensions;
pub mod h1;
pub mod header;
#[cfg(all(target_os = "linux", target_env = ""))]
pub mod method;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/method.rs"]
pub mod method;
#[cfg(all(target_os = "linux", target_env = ""))]
pub mod request;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/request.rs"]
pub mod request;
#[cfg(all(target_os = "linux", target_env = ""))]
pub mod response;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/response.rs"]
pub mod response;
#[cfg(all(target_os = "linux", target_env = ""))]
pub mod status;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/status.rs"]
pub mod status;
mod text;
#[cfg(all(target_os = "linux", target_env = ""))]
mod token;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/token.rs"]
mod token;
pub mod uri;
#[cfg(all(target_os = "linux", target_env = ""))]
mod version;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/version.rs"]
mod version;

pub use body::Body;
pub use bytes::Bytes;
pub use convert::IntoPart;
pub use error::{BoxError, Error, Result};
pub use extensions::Extensions;
pub use header::{HeaderMap, HeaderName, HeaderValue};
pub use method::Method;
pub use request::Request;
pub use response::Response;
pub use status::StatusCode;
pub use uri::Uri;
pub use version::Version;
