use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

/// A request method.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Method(Inner);

#[derive(Clone, PartialEq, Eq, Hash)]
enum Inner {
    Options,
    Get,
    Post,
    Put,
    Delete,
    Head,
    Trace,
    Connect,
    Patch,
    Other(Arc<str>),
}

/// The bytes that names of methods and headers are made of: RFC 9110's tokens.
pub(crate) fn is_token(b: u8) -> bool {
    matches!(b,
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9'
        | b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+'
        | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~')
}

impl Method {
    pub const OPTIONS: Method = Method(Inner::Options);
    pub const GET: Method = Method(Inner::Get);
    pub const POST: Method = Method(Inner::Post);
    pub const PUT: Method = Method(Inner::Put);
    pub const DELETE: Method = Method(Inner::Delete);
    pub const HEAD: Method = Method(Inner::Head);
    pub const TRACE: Method = Method(Inner::Trace);
    pub const CONNECT: Method = Method(Inner::Connect);
    pub const PATCH: Method = Method(Inner::Patch);

    pub fn from_bytes(name: &[u8]) -> Result<Method, InvalidMethod> {
        let inner = match name {
            b"GET" => Inner::Get,
            b"POST" => Inner::Post,
            b"PUT" => Inner::Put,
            b"DELETE" => Inner::Delete,
            b"HEAD" => Inner::Head,
            b"OPTIONS" => Inner::Options,
            b"PATCH" => Inner::Patch,
            b"TRACE" => Inner::Trace,
            b"CONNECT" => Inner::Connect,
            other => {
                if other.is_empty() || !other.iter().all(|b| is_token(*b)) {
                    return Err(InvalidMethod(()));
                }
                match std::str::from_utf8(other) {
                    Ok(text) => Inner::Other(Arc::from(text)),
                    Err(_) => return Err(InvalidMethod(())),
                }
            }
        };
        Ok(Method(inner))
    }

    pub fn as_str(&self) -> &str {
        match &self.0 {
            Inner::Options => "OPTIONS",
            Inner::Get => "GET",
            Inner::Post => "POST",
            Inner::Put => "PUT",
            Inner::Delete => "DELETE",
            Inner::Head => "HEAD",
            Inner::Trace => "TRACE",
            Inner::Connect => "CONNECT",
            Inner::Patch => "PATCH",
            Inner::Other(name) => name,
        }
    }

    pub fn is_safe(&self) -> bool {
        matches!(
            self.0,
            Inner::Get | Inner::Head | Inner::Options | Inner::Trace
        )
    }

    pub fn is_idempotent(&self) -> bool {
        matches!(self.0, Inner::Put | Inner::Delete) || self.is_safe()
    }
}

impl Default for Method {
    fn default() -> Method {
        Method::GET
    }
}

impl AsRef<str> for Method {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Debug for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl PartialOrd for Method {
    fn partial_cmp(&self, other: &Method) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Method {
    fn cmp(&self, other: &Method) -> std::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialEq<&Method> for Method {
    fn eq(&self, other: &&Method) -> bool {
        *self == **other
    }
}

impl PartialEq<Method> for &Method {
    fn eq(&self, other: &Method) -> bool {
        **self == *other
    }
}

impl PartialEq<&str> for Method {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<Method> for &str {
    fn eq(&self, other: &Method) -> bool {
        *self == other.as_str()
    }
}

/// Stands for `PartialEq<str>`, which Rattle has no way to say: `request.method() == "GET"`.
impl PartialEq<&str> for &Method {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl From<&Method> for Method {
    fn from(method: &Method) -> Method {
        method.clone()
    }
}

impl TryFrom<&[u8]> for Method {
    type Error = InvalidMethod;

    fn try_from(name: &[u8]) -> Result<Method, InvalidMethod> {
        Method::from_bytes(name)
    }
}

impl TryFrom<&str> for Method {
    type Error = InvalidMethod;

    fn try_from(name: &str) -> Result<Method, InvalidMethod> {
        Method::from_bytes(name.as_bytes())
    }
}

impl FromStr for Method {
    type Err = InvalidMethod;

    fn from_str(name: &str) -> Result<Method, InvalidMethod> {
        Method::from_bytes(name.as_bytes())
    }
}

pub struct InvalidMethod(());

impl fmt::Debug for InvalidMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InvalidMethod")
    }
}

impl fmt::Display for InvalidMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid HTTP method")
    }
}

impl std::error::Error for InvalidMethod {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_and_other_names() {
        assert_eq!(Method::from_bytes(b"PATCH").unwrap(), Method::PATCH);
        assert_eq!(Method::from_bytes(b"get").unwrap().as_str(), "get");
        assert!(Method::from_bytes(b"get").unwrap() != Method::GET);
        assert!(Method::from_bytes(b"").is_err());
        assert!(Method::from_bytes(b"A B").is_err());
        assert!(Method::DELETE.is_idempotent() && !Method::DELETE.is_safe());
        let method = &Method::GET;
        assert!(method == "GET" && *method == "GET" && method == Method::GET);
        assert!(matches!(*method, Method::GET | Method::HEAD));
    }
}
