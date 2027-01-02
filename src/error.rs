use std::convert::Infallible;
use std::fmt;

use crate::header::{InvalidHeaderName, InvalidHeaderValue, MaxSizeReached};
use crate::method::InvalidMethod;
use crate::status::InvalidStatusCode;
use crate::uri::{InvalidUri, InvalidUriParts};

/// Why a request or a response could not be built.
pub struct Error(Kind);

pub type Result<T> = std::result::Result<T, Error>;

enum Kind {
    StatusCode(InvalidStatusCode),
    Method(InvalidMethod),
    Uri(InvalidUri),
    UriParts(InvalidUriParts),
    HeaderName(InvalidHeaderName),
    HeaderValue(InvalidHeaderValue),
    MaxSizeReached(MaxSizeReached),
}

impl Error {
    pub fn get_ref(&self) -> &(dyn std::error::Error + 'static) {
        match &self.0 {
            Kind::StatusCode(e) => e,
            Kind::Method(e) => e,
            Kind::Uri(e) => e,
            Kind::UriParts(e) => e,
            Kind::HeaderName(e) => e,
            Kind::HeaderValue(e) => e,
            Kind::MaxSizeReached(e) => e,
        }
    }
}

impl Error {
    /// Whether it is that a URI's part is empty text.
    pub(crate) fn is_empty_uri(&self) -> bool {
        matches!(&self.0, Kind::Uri(e) if e.is_empty())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Kind::StatusCode(e) => e.fmt(f),
            Kind::Method(e) => e.fmt(f),
            Kind::Uri(e) => e.fmt(f),
            Kind::UriParts(e) => e.fmt(f),
            Kind::HeaderName(e) => e.fmt(f),
            Kind::HeaderValue(e) => e.fmt(f),
            Kind::MaxSizeReached(e) => e.fmt(f),
        }
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "http::Error({})", self)
    }
}

impl std::error::Error for Error {}

macro_rules! from {
    ($($ty:ident $kind:ident;)*) => {
        $(
            impl From<$ty> for Error {
                fn from(e: $ty) -> Error {
                    Error(Kind::$kind(e))
                }
            }
        )*
    };
}

from! {
    InvalidStatusCode StatusCode;
    InvalidMethod Method;
    InvalidUri Uri;
    InvalidUriParts UriParts;
    InvalidHeaderName HeaderName;
    InvalidHeaderValue HeaderValue;
    MaxSizeReached MaxSizeReached;
}

impl From<Infallible> for Error {
    fn from(e: Infallible) -> Error {
        match e {}
    }
}

/// What a body or a service may fail with.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
