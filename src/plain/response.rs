//! Responses.
//! This is `../response.rt` without its contracts, for cargo. `oracle/tests/twin.rs` compares the two.

use std::any::Any;
use std::fmt;

use crate::convert::IntoPart;
use crate::error::Result;
use crate::extensions::Extensions;
use crate::header::{HeaderMap, HeaderName, HeaderValue};
use crate::status::StatusCode;
use crate::version::Version;

/// A head and a body.
#[derive(Clone, Default)]
pub struct Response<T> {
    head: Parts,
    body: T,
}

/// The head of a response.
#[derive(Clone, Default)]
pub struct Parts {
    pub status: StatusCode,
    pub version: Version,
    pub headers: HeaderMap,
    pub extensions: Extensions,
}

impl Response<()> {
    pub fn builder() -> Builder {
        Builder::new()
    }
}

impl<T> Response<T> {
    /// `200 OK` with this body.
    pub fn new(body: T) -> Response<T> {
        Response {
            head: Parts::default(),
            body,
        }
    }

    pub fn status(&self) -> StatusCode {
        self.head.status
    }

    pub fn status_mut(&mut self) -> &mut StatusCode {
        &mut self.head.status
    }

    pub fn version(&self) -> Version {
        self.head.version
    }

    pub fn version_mut(&mut self) -> &mut Version {
        &mut self.head.version
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.head.headers
    }

    pub fn headers_mut(&mut self) -> &mut HeaderMap {
        &mut self.head.headers
    }

    pub fn extensions(&self) -> &Extensions {
        &self.head.extensions
    }

    pub fn extensions_mut(&mut self) -> &mut Extensions {
        &mut self.head.extensions
    }

    pub fn body(&self) -> &T {
        &self.body
    }

    pub fn body_mut(&mut self) -> &mut T {
        &mut self.body
    }

    pub fn into_body(self) -> T {
        self.body
    }

    pub fn from_parts(head: Parts, body: T) -> Response<T> {
        Response { head, body }
    }

    pub fn into_parts(self) -> (Parts, T) {
        (self.head, self.body)
    }

    /// The same head with another body.
    pub fn map<F, U>(self, change: F) -> Response<U>
    where
        F: FnOnce(T) -> U,
    {
        Response {
            head: self.head,
            body: change(self.body),
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for Response<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.head.status)
            .field("version", &self.head.version)
            .field("headers", &self.head.headers)
            .field("body", &self.body)
            .finish()
    }
}

impl fmt::Debug for Parts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parts")
            .field("status", &self.status)
            .field("version", &self.version)
            .field("headers", &self.headers)
            .finish()
    }
}

/// Builds a response step by step. The first error is kept until `body`.
#[derive(Debug)]
pub struct Builder {
    parts: Result<Parts>,
}

impl Default for Builder {
    fn default() -> Builder {
        Builder::new()
    }
}

impl Builder {
    pub fn new() -> Builder {
        Builder {
            parts: Ok(Parts::default()),
        }
    }

    pub fn status<T>(mut self, status: T) -> Builder
    where
        T: IntoPart<StatusCode>,
    {
        if let Ok(parts) = &mut self.parts {
            match status.into_part() {
                Ok(status) => parts.status = status,
                Err(e) => self.parts = Err(e),
            }
        }
        self
    }

    /// Adds a value.
    pub fn header<K, V>(mut self, name: K, value: V) -> Builder
    where
        K: IntoPart<HeaderName>,
        V: IntoPart<HeaderValue>,
    {
        if let Ok(parts) = &mut self.parts {
            let name: HeaderName = match name.into_part() {
                Ok(name) => name,
                Err(e) => return Builder { parts: Err(e) },
            };
            let value: HeaderValue = match value.into_part() {
                Ok(value) => value,
                Err(e) => return Builder { parts: Err(e) },
            };
            if let Err(e) = parts.headers.try_append(name, value) {
                return Builder {
                    parts: Err(e.into()),
                };
            }
        }
        self
    }

    pub fn version(mut self, version: Version) -> Builder {
        if let Ok(parts) = &mut self.parts {
            parts.version = version;
        }
        self
    }

    pub fn extension<T: Any + Clone + Send + Sync>(mut self, value: T) -> Builder {
        if let Ok(parts) = &mut self.parts {
            parts.extensions.insert(value);
        }
        self
    }

    /// None after an error.
    pub fn headers_ref(&self) -> Option<&HeaderMap> {
        match &self.parts {
            Ok(parts) => Some(&parts.headers),
            Err(_) => None,
        }
    }

    pub fn headers_mut(&mut self) -> Option<&mut HeaderMap> {
        match &mut self.parts {
            Ok(parts) => Some(&mut parts.headers),
            Err(_) => None,
        }
    }

    pub fn extensions_mut(&mut self) -> Option<&mut Extensions> {
        match &mut self.parts {
            Ok(parts) => Some(&mut parts.extensions),
            Err(_) => None,
        }
    }

    /// Gives the response, or the first error of the steps before.
    pub fn body<T>(self, body: T) -> Result<Response<T>> {
        Ok(Response {
            head: self.parts?,
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_takes_apart() {
        let response = Response::builder()
            .status(404u16)
            .header("a", "b")
            .body("x")
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let (parts, body) = response.into_parts();
        let mut response = Response::from_parts(parts, body.len());
        *response.status_mut() = StatusCode::OK;
        assert_eq!((response.status().as_u16(), *response.body()), (200, 1));
        assert!(Response::builder().status(1000u16).body(()).is_err());
        assert!(
            Response::builder()
                .status(StatusCode::OK)
                .header("", "")
                .body(())
                .is_err()
        );
    }
}
