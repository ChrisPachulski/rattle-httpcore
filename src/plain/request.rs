//! Requests.
//! This is `../request.rt` without its contracts, for cargo. `oracle/tests/twin.rs` compares the two.

use std::any::Any;
use std::fmt;

use crate::convert::IntoPart;
use crate::error::Result;
use crate::extensions::Extensions;
use crate::header::{HeaderMap, HeaderName, HeaderValue};
use crate::method::Method;
use crate::uri::Uri;
use crate::version::Version;

/// A head and a body.
#[derive(Clone, Default)]
pub struct Request<T> {
    head: Parts,
    body: T,
}

/// The head of a request.
#[derive(Clone, Default)]
pub struct Parts {
    pub method: Method,
    pub uri: Uri,
    pub version: Version,
    pub headers: HeaderMap,
    pub extensions: Extensions,
}

/// Starts a `Builder` with a method and a URI.
macro_rules! shortcuts {
    ($($name:ident $method:ident;)*) => {
        impl Request<()> {
            pub fn builder() -> Builder {
                Builder::new()
            }

            $(
                pub fn $name<T>(uri: T) -> Builder
                where
                    T: IntoPart<Uri>,
                {
                    Builder::new().method(Method::$method).uri(uri)
                }
            )*
        }
    };
}

shortcuts! {
    get GET;
    post POST;
    put PUT;
    delete DELETE;
    head HEAD;
    options OPTIONS;
    patch PATCH;
    trace TRACE;
    connect CONNECT;
}

impl<T> Request<T> {
    /// `GET /` with this body.
    pub fn new(body: T) -> Request<T> {
        Request {
            head: Parts::default(),
            body,
        }
    }

    pub fn method(&self) -> &Method {
        &self.head.method
    }

    pub fn method_mut(&mut self) -> &mut Method {
        &mut self.head.method
    }

    pub fn uri(&self) -> &Uri {
        &self.head.uri
    }

    pub fn uri_mut(&mut self) -> &mut Uri {
        &mut self.head.uri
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

    pub fn from_parts(head: Parts, body: T) -> Request<T> {
        Request { head, body }
    }

    pub fn into_parts(self) -> (Parts, T) {
        (self.head, self.body)
    }

    /// The same head with another body.
    pub fn map<F, U>(self, change: F) -> Request<U>
    where
        F: FnOnce(T) -> U,
    {
        Request {
            head: self.head,
            body: change(self.body),
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for Request<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.head.method)
            .field("uri", &self.head.uri)
            .field("version", &self.head.version)
            .field("headers", &self.head.headers)
            .field("body", &self.body)
            .finish()
    }
}

impl fmt::Debug for Parts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parts")
            .field("method", &self.method)
            .field("uri", &self.uri)
            .field("version", &self.version)
            .field("headers", &self.headers)
            .finish()
    }
}

/// Builds a request step by step. The first error is kept until `body`.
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

    pub fn method<T>(mut self, method: T) -> Builder
    where
        T: IntoPart<Method>,
    {
        if let Ok(parts) = &mut self.parts {
            match method.into_part() {
                Ok(method) => parts.method = method,
                Err(e) => self.parts = Err(e),
            }
        }
        self
    }

    pub fn uri<T>(mut self, uri: T) -> Builder
    where
        T: IntoPart<Uri>,
    {
        if let Ok(parts) = &mut self.parts {
            match uri.into_part() {
                Ok(uri) => parts.uri = uri,
                Err(e) => self.parts = Err(e),
            }
        }
        self
    }

    pub fn uri_ref(&self) -> Option<&Uri> {
        match &self.parts {
            Ok(parts) => Some(&parts.uri),
            Err(_) => None,
        }
    }

    pub fn method_ref(&self) -> Option<&Method> {
        match &self.parts {
            Ok(parts) => Some(&parts.method),
            Err(_) => None,
        }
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

    /// Gives the request, or the first error of the steps before.
    pub fn body<T>(self, body: T) -> Result<Request<T>> {
        Ok(Request {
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
        let request = Request::builder()
            .method("PUT")
            .uri("/a?b")
            .header("X-A", "1")
            .header(crate::header::ACCEPT, HeaderValue::from_static("2"))
            .header("x-a", 3u16)
            .extension(5u8)
            .body("body")
            .unwrap();
        assert_eq!(
            (request.method(), request.uri().path()),
            (&Method::PUT, "/a")
        );
        assert_eq!(request.headers().get_all("x-a").iter().count(), 2);
        assert_eq!(request.extensions().get::<u8>(), Some(&5));
        let (parts, body) = request.map(|body| body.len()).into_parts();
        assert_eq!((parts.headers.len(), body), (3, 4));
        let request = Request::from_parts(parts, ());
        assert_eq!(request.version(), Version::HTTP_11);
    }

    #[test]
    fn keeps_the_first_error() {
        let why = Request::get("/ ").header("a b", "").body(()).unwrap_err();
        assert_eq!(why.to_string(), "invalid uri character");
        let why = Request::post("/")
            .header("a b", "")
            .uri(" ")
            .body(())
            .unwrap_err();
        assert_eq!(why.to_string(), "invalid HTTP header name");
        assert!(Request::get("/").header("a", "\n").body(()).is_err());
        assert!(Request::builder().method("").body(()).is_err());
    }
}
