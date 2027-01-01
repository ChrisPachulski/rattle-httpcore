//! Request targets and the parts of a URI, parsed and checked as the `http` crate does.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use crate::bytes::Bytes;
use crate::convert::IntoPart;
use crate::text::Text;

/// `/path?query`, `http://host/path?query`, `host:port` or `*`.
#[derive(Clone)]
pub struct Uri {
    scheme: Option<Scheme>,
    /// Empty if there is none.
    authority: Authority,
    path_and_query: PathAndQuery,
}

/// The parts of a `Uri`, to take it apart and to put one together.
#[derive(Debug, Default)]
pub struct Parts {
    pub scheme: Option<Scheme>,
    pub authority: Option<Authority>,
    pub path_and_query: Option<PathAndQuery>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ErrorKind {
    InvalidUriChar,
    InvalidScheme,
    InvalidAuthority,
    InvalidFormat,
    SchemeMissing,
    AuthorityMissing,
    PathAndQueryMissing,
    PathDoesNotStartWithSlash,
    TooLong,
    Empty,
    SchemeTooLong,
}

impl ErrorKind {
    fn text(self) -> &'static str {
        match self {
            ErrorKind::InvalidUriChar => "invalid uri character",
            ErrorKind::InvalidScheme => "invalid scheme",
            ErrorKind::InvalidAuthority => "invalid authority",
            ErrorKind::InvalidFormat => "invalid format",
            ErrorKind::SchemeMissing => "scheme missing",
            ErrorKind::AuthorityMissing => "authority missing",
            ErrorKind::PathAndQueryMissing => "path missing",
            ErrorKind::PathDoesNotStartWithSlash => "path does not start with slash",
            ErrorKind::TooLong => "uri too long",
            ErrorKind::Empty => "empty string",
            ErrorKind::SchemeTooLong => "scheme too long",
        }
    }
}

#[derive(Debug)]
pub struct InvalidUri(ErrorKind);

#[derive(Debug)]
pub struct InvalidUriParts(InvalidUri);

impl InvalidUri {
    pub(crate) fn is_empty(&self) -> bool {
        self.0 == ErrorKind::Empty
    }
}

impl fmt::Display for InvalidUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.text())
    }
}

impl std::error::Error for InvalidUri {}

impl fmt::Display for InvalidUriParts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl std::error::Error for InvalidUriParts {}

/// Longer URIs are refused.
const MAX_LEN: usize = 65534;

fn text_of(bytes: &[u8]) -> Result<&str, InvalidUri> {
    std::str::from_utf8(bytes).map_err(|_| InvalidUri(ErrorKind::InvalidUriChar))
}

impl Uri {
    pub fn builder() -> Builder {
        Builder::new()
    }

    /// Parses bytes, which need not be UTF-8 to be refused.
    fn parse(s: &[u8]) -> Result<Uri, InvalidUri> {
        if s.len() > MAX_LEN {
            return Err(InvalidUri(ErrorKind::TooLong));
        }
        match s {
            [] => return Err(InvalidUri(ErrorKind::Empty)),
            [b'/'] => return Ok(Uri::from(PathAndQuery::slash())),
            [b'*'] => {
                return Ok(Uri::from(PathAndQuery {
                    data: Text::Static("*"),
                    query: None,
                }));
            }
            [_] => return Ok(Uri::from(Authority::parse(s)?)),
            [b'/', ..] => return Ok(Uri::from(PathAndQuery::parse(s)?)),
            _ => {}
        }
        let (scheme, rest) = Scheme::parse_prefix(s)?;
        let authority_end = check_authority(rest)?;
        let Some(scheme) = scheme else {
            if authority_end != rest.len() {
                return Err(InvalidUri(ErrorKind::InvalidFormat));
            }
            return Ok(Uri::from(Authority {
                data: Text::new(text_of(rest)?),
            }));
        };
        // Authority "/path" after "scheme://" has no host.
        if authority_end == 0 {
            return Err(InvalidUri(ErrorKind::InvalidFormat));
        }
        let (authority, path) = rest.split_at(authority_end);
        let path_and_query = if path.is_empty() {
            PathAndQuery::slash()
        } else {
            PathAndQuery::parse(path)?
        };
        Ok(Uri {
            scheme: Some(scheme),
            authority: Authority {
                data: Text::new(text_of(authority)?),
            },
            path_and_query,
        })
    }

    pub fn from_parts(parts: Parts) -> Result<Uri, InvalidUriParts> {
        let missing = if parts.scheme.is_some() {
            if parts.authority.is_none() {
                Some(ErrorKind::AuthorityMissing)
            } else if parts.path_and_query.is_none() {
                Some(ErrorKind::PathAndQueryMissing)
            } else {
                None
            }
        } else if parts.authority.is_some() && parts.path_and_query.is_some() {
            Some(ErrorKind::SchemeMissing)
        } else {
            None
        };
        if let Some(kind) = missing {
            return Err(InvalidUriParts(InvalidUri(kind)));
        }
        Ok(Uri {
            scheme: parts.scheme,
            authority: parts.authority.unwrap_or(Authority::EMPTY),
            path_and_query: parts.path_and_query.unwrap_or(PathAndQuery::EMPTY),
        })
    }

    /// Panics if `uri` is invalid.
    pub fn from_static(uri: &'static str) -> Uri {
        match Uri::parse(uri.as_bytes()) {
            Ok(uri) => uri,
            Err(e) => panic!("static str is not valid URI: {}", e),
        }
    }

    pub fn from_maybe_shared(uri: Bytes) -> Result<Uri, InvalidUri> {
        Uri::parse(uri.as_slice())
    }

    pub fn into_parts(self) -> Parts {
        Parts {
            path_and_query: if self.has_path() {
                Some(self.path_and_query)
            } else {
                None
            },
            scheme: self.scheme,
            authority: if self.authority.data.is_empty() {
                None
            } else {
                Some(self.authority)
            },
        }
    }

    fn has_path(&self) -> bool {
        !self.path_and_query.data.is_empty() || self.scheme.is_some()
    }

    pub fn path_and_query(&self) -> Option<&PathAndQuery> {
        if self.scheme.is_some() || self.authority.data.is_empty() {
            Some(&self.path_and_query)
        } else {
            None
        }
    }

    pub fn path(&self) -> &str {
        if self.has_path() {
            self.path_and_query.path()
        } else {
            ""
        }
    }

    pub fn query(&self) -> Option<&str> {
        self.path_and_query.query()
    }

    pub fn scheme(&self) -> Option<&Scheme> {
        self.scheme.as_ref()
    }

    pub fn scheme_str(&self) -> Option<&str> {
        match &self.scheme {
            Some(scheme) => Some(scheme.as_str()),
            None => None,
        }
    }

    pub fn authority(&self) -> Option<&Authority> {
        if self.authority.data.is_empty() {
            None
        } else {
            Some(&self.authority)
        }
    }

    pub fn host(&self) -> Option<&str> {
        match self.authority() {
            Some(authority) => Some(authority.host()),
            None => None,
        }
    }

    pub fn port(&self) -> Option<Port<'_>> {
        self.authority()?.port()
    }

    pub fn port_u16(&self) -> Option<u16> {
        self.authority()?.port_u16()
    }
}

/// `/`.
impl Default for Uri {
    fn default() -> Uri {
        Uri::from(PathAndQuery::slash())
    }
}

impl fmt::Display for Uri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(scheme) = &self.scheme {
            f.write_str(scheme.as_str())?;
            f.write_str("://")?;
        }
        f.write_str(self.authority.as_str())?;
        // After an authority the `*` would be a part of it.
        if self.authority.data.is_empty() || self.path() != "*" {
            f.write_str(self.path())?;
        }
        if let Some(query) = self.query() {
            f.write_str("?")?;
            f.write_str(query)?;
        }
        Ok(())
    }
}

impl fmt::Debug for Uri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Schemes and authorities compare in any case.
impl PartialEq for Uri {
    fn eq(&self, other: &Uri) -> bool {
        self.scheme == other.scheme
            && self.authority == other.authority
            && self.path() == other.path()
            && self.query() == other.query()
    }
}

impl Eq for Uri {}

impl Hash for Uri {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.scheme.hash(state);
        self.authority.hash(state);
        self.path().hash(state);
        self.query().hash(state);
    }
}

/// If `all` starts with `start`, the rest. In any case.
fn after<'a>(all: &'a [u8], start: &str) -> Option<&'a [u8]> {
    let start = start.as_bytes();
    if all.len() >= start.len() && all[..start.len()].eq_ignore_ascii_case(start) {
        Some(&all[start.len()..])
    } else {
        None
    }
}

/// Compares text with a URI that need not be written as this one prints: the slash after the
/// authority and an empty query may be missing, and a fragment is ignored.
fn is_written_as(uri: &Uri, text: &str) -> bool {
    let mut rest = text.as_bytes();
    let mut is_absolute = false;
    if let Some(scheme) = &uri.scheme {
        is_absolute = true;
        rest = match after(rest, scheme.as_str()) {
            Some(rest) => rest,
            None => return false,
        };
        rest = match after(rest, "://") {
            Some(rest) => rest,
            None => return false,
        };
    }
    if let Some(authority) = uri.authority() {
        is_absolute = true;
        rest = match after(rest, authority.as_str()) {
            Some(rest) => rest,
            None => return false,
        };
    }
    let path = uri.path().as_bytes();
    if rest.len() >= path.len() && &rest[..path.len()] == path {
        rest = &rest[path.len()..];
    } else if !(is_absolute && uri.path() == "/") {
        return false;
    }
    if let Some(query) = uri.query() {
        let query = query.as_bytes();
        if rest.is_empty() {
            return query.is_empty();
        }
        if rest[0] != b'?' {
            return false;
        }
        rest = &rest[1..];
        if rest.len() < query.len() || &rest[..query.len()] != query {
            return false;
        }
        rest = &rest[query.len()..];
    }
    rest.is_empty() || rest[0] == b'#'
}

impl PartialEq<&str> for Uri {
    fn eq(&self, other: &&str) -> bool {
        is_written_as(self, other)
    }
}

impl PartialEq<Uri> for &str {
    fn eq(&self, other: &Uri) -> bool {
        is_written_as(other, self)
    }
}

/// Stands for `PartialEq<str>`, which Rattle has no way to say.
impl PartialEq<&str> for &Uri {
    fn eq(&self, other: &&str) -> bool {
        is_written_as(self, other)
    }
}

impl From<Authority> for Uri {
    fn from(authority: Authority) -> Uri {
        Uri {
            scheme: None,
            authority,
            path_and_query: PathAndQuery::EMPTY,
        }
    }
}

impl From<PathAndQuery> for Uri {
    fn from(path_and_query: PathAndQuery) -> Uri {
        Uri {
            scheme: None,
            authority: Authority::EMPTY,
            path_and_query,
        }
    }
}

impl From<Uri> for Parts {
    fn from(uri: Uri) -> Parts {
        uri.into_parts()
    }
}

impl TryFrom<Parts> for Uri {
    type Error = InvalidUriParts;

    fn try_from(parts: Parts) -> Result<Uri, InvalidUriParts> {
        Uri::from_parts(parts)
    }
}

/// Never fails.
impl TryFrom<&Uri> for Uri {
    type Error = crate::Error;

    fn try_from(uri: &Uri) -> Result<Uri, crate::Error> {
        Ok(uri.clone())
    }
}

macro_rules! parse_from {
    ($($target:ident)*) => {
        $(
            impl FromStr for $target {
                type Err = InvalidUri;

                fn from_str(s: &str) -> Result<$target, InvalidUri> {
                    $target::parse(s.as_bytes())
                }
            }

            impl TryFrom<&str> for $target {
                type Error = InvalidUri;

                fn try_from(s: &str) -> Result<$target, InvalidUri> {
                    $target::parse(s.as_bytes())
                }
            }

            impl TryFrom<&String> for $target {
                type Error = InvalidUri;

                fn try_from(s: &String) -> Result<$target, InvalidUri> {
                    $target::parse(s.as_bytes())
                }
            }

            impl TryFrom<String> for $target {
                type Error = InvalidUri;

                fn try_from(s: String) -> Result<$target, InvalidUri> {
                    $target::parse(s.as_bytes())
                }
            }

            impl TryFrom<&[u8]> for $target {
                type Error = InvalidUri;

                fn try_from(s: &[u8]) -> Result<$target, InvalidUri> {
                    $target::parse(s)
                }
            }

            impl TryFrom<Vec<u8>> for $target {
                type Error = InvalidUri;

                fn try_from(s: Vec<u8>) -> Result<$target, InvalidUri> {
                    $target::parse(s.as_slice())
                }
            }
        )*
    };
}

parse_from!(Uri Scheme Authority PathAndQuery);

// --- scheme ----------------------------------------------------------------------------------

/// `http`, `https` or another.
#[derive(Clone)]
pub struct Scheme(Text);

const MAX_SCHEME_LEN: usize = 64;

fn is_scheme_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.' | b'~')
}

impl Scheme {
    pub const HTTP: Scheme = Scheme(Text::Static("http"));
    pub const HTTPS: Scheme = Scheme(Text::Static("https"));

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// All of `s`.
    fn parse(s: &[u8]) -> Result<Scheme, InvalidUri> {
        if s.eq_ignore_ascii_case(b"http") {
            return Ok(Scheme::HTTP);
        }
        if s.eq_ignore_ascii_case(b"https") {
            return Ok(Scheme::HTTPS);
        }
        if s.len() > MAX_SCHEME_LEN {
            return Err(InvalidUri(ErrorKind::SchemeTooLong));
        }
        if !s.iter().all(|b| is_scheme_byte(*b)) {
            return Err(InvalidUri(ErrorKind::InvalidScheme));
        }
        Ok(Scheme(Text::new(text_of(s)?)))
    }

    /// The scheme before a `://`, if there is one, and what follows that.
    fn parse_prefix(s: &[u8]) -> Result<(Option<Scheme>, &[u8]), InvalidUri> {
        if let Some(rest) = after(s, "http://") {
            return Ok((Some(Scheme::HTTP), rest));
        }
        if let Some(rest) = after(s, "https://") {
            return Ok((Some(Scheme::HTTPS), rest));
        }
        if s.len() > 3 {
            for (i, b) in s.iter().enumerate() {
                if *b == b':' {
                    if s.len() < i + 3 || &s[i + 1..i + 3] != b"//" {
                        break;
                    }
                    if i > MAX_SCHEME_LEN {
                        return Err(InvalidUri(ErrorKind::SchemeTooLong));
                    }
                    return Ok((Some(Scheme(Text::new(text_of(&s[..i])?))), &s[i + 3..]));
                }
                if !is_scheme_byte(*b) {
                    break;
                }
            }
        }
        Ok((None, s))
    }
}

impl PartialEq for Scheme {
    fn eq(&self, other: &Scheme) -> bool {
        self.as_str().eq_ignore_ascii_case(other.as_str())
    }
}

impl Eq for Scheme {}

impl Hash for Scheme {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().to_ascii_lowercase().hash(state);
    }
}

impl PartialEq<&str> for Scheme {
    fn eq(&self, other: &&str) -> bool {
        self.as_str().eq_ignore_ascii_case(other)
    }
}

impl AsRef<str> for Scheme {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for Scheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Scheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

// --- authority -------------------------------------------------------------------------------

/// `user:password@host:port`, of which only the host is required.
#[derive(Clone)]
pub struct Authority {
    data: Text,
}

/// The bytes that may stand in an authority, or end it.
fn is_authority_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#'
                | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b'-'
                | b'.'
                | b'/'
                | b':'
                | b';'
                | b'='
                | b'?'
                | b'@'
                | b'['
                | b']'
                | b'_'
                | b'~'
        )
}

/// Where the authority at the start of `s` ends.
fn check_authority(s: &[u8]) -> Result<usize, InvalidUri> {
    const INVALID: InvalidUri = InvalidUri(ErrorKind::InvalidAuthority);
    /// Those of an IPv6 address and of a port.
    const MAX_COLONS: u32 = 8;
    if s.is_empty() {
        return Err(InvalidUri(ErrorKind::Empty));
    }
    let mut colons = 0u32;
    let mut has_start = false;
    let mut has_end = false;
    let mut has_percent = false;
    let mut end = s.len();
    let mut at_sign = s.len();
    for (i, b) in s.iter().enumerate() {
        match *b {
            b'/' | b'?' | b'#' => {
                end = i;
                break;
            }
            b':' => {
                if colons >= MAX_COLONS {
                    return Err(INVALID);
                }
                colons += 1;
            }
            b'[' => {
                if has_percent || has_start {
                    return Err(INVALID);
                }
                has_start = true;
            }
            b']' => {
                if !has_start || has_end {
                    return Err(INVALID);
                }
                has_end = true;
                colons = 0;
                has_percent = false;
            }
            b'@' => {
                at_sign = i;
                colons = 0;
                has_percent = false;
            }
            // Fine in a user's name, but not in a host. So it is an error unless an @ follows.
            b'%' => has_percent = true,
            other => {
                if !is_authority_byte(other) {
                    return Err(InvalidUri(ErrorKind::InvalidUriChar));
                }
            }
        }
    }
    if has_start != has_end || colons > 1 || end > 0 && at_sign == end - 1 || has_percent {
        return Err(INVALID);
    }
    Ok(end)
}

impl Authority {
    const EMPTY: Authority = Authority { data: Text::EMPTY };

    fn parse(s: &[u8]) -> Result<Authority, InvalidUri> {
        if check_authority(s)? != s.len() {
            return Err(InvalidUri(ErrorKind::InvalidUriChar));
        }
        Ok(Authority {
            data: Text::new(text_of(s)?),
        })
    }

    /// Panics if `authority` is invalid.
    pub fn from_static(authority: &'static str) -> Authority {
        Authority::parse(authority.as_bytes()).expect("static str is not valid authority")
    }

    pub fn as_str(&self) -> &str {
        self.data.as_str()
    }

    /// With its brackets if it is an IPv6 address.
    pub fn host(&self) -> &str {
        let all = self.as_str();
        let host_port = match all.rfind('@') {
            Some(at) => &all[at + 1..],
            None => all,
        };
        let end = if host_port.starts_with('[') {
            host_port.find(']').map(|i| i + 1)
        } else {
            host_port.find(':')
        };
        &host_port[..end.unwrap_or(host_port.len())]
    }

    /// None if it isn't a number up to 65535, too.
    pub fn port(&self) -> Option<Port<'_>> {
        let all = self.as_str();
        let text = &all[all.rfind(':')? + 1..];
        match text.parse::<u16>() {
            Ok(number) => Some(Port { number, text }),
            Err(_) => None,
        }
    }

    pub fn port_u16(&self) -> Option<u16> {
        Some(self.port()?.number)
    }
}

/// In any case, as all comparisons of authorities.
impl PartialEq for Authority {
    fn eq(&self, other: &Authority) -> bool {
        self.as_str().eq_ignore_ascii_case(other.as_str())
    }
}

impl Eq for Authority {}

impl PartialEq<&str> for Authority {
    fn eq(&self, other: &&str) -> bool {
        self.as_str().eq_ignore_ascii_case(other)
    }
}

impl PartialEq<Authority> for &str {
    fn eq(&self, other: &Authority) -> bool {
        self.eq_ignore_ascii_case(other.as_str())
    }
}

impl PartialEq<String> for Authority {
    fn eq(&self, other: &String) -> bool {
        self.as_str().eq_ignore_ascii_case(other.as_str())
    }
}

impl PartialOrd for Authority {
    fn partial_cmp(&self, other: &Authority) -> Option<Ordering> {
        let left = self.as_str().to_ascii_lowercase();
        Some(
            left.as_bytes()
                .cmp(other.as_str().to_ascii_lowercase().as_bytes()),
        )
    }
}

impl Hash for Authority {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().to_ascii_lowercase().hash(state);
    }
}

impl AsRef<str> for Authority {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for Authority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Authority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The number after an authority's last colon.
#[derive(Clone, Copy)]
pub struct Port<'a> {
    number: u16,
    text: &'a str,
}

impl<'a> Port<'a> {
    pub fn as_u16(&self) -> u16 {
        self.number
    }

    /// As it was written, perhaps with zeros in front.
    pub fn as_str(&self) -> &'a str {
        self.text
    }
}

impl From<Port<'_>> for u16 {
    fn from(port: Port<'_>) -> u16 {
        port.number
    }
}

impl PartialEq for Port<'_> {
    fn eq(&self, other: &Port<'_>) -> bool {
        self.number == other.number
    }
}

impl PartialEq<u16> for Port<'_> {
    fn eq(&self, other: &u16) -> bool {
        self.number == *other
    }
}

impl fmt::Display for Port<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.number, f)
    }
}

impl fmt::Debug for Port<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Port").field(&self.number).finish()
    }
}

// --- path and query --------------------------------------------------------------------------

/// `/path?query`, or `*`.
#[derive(Clone)]
pub struct PathAndQuery {
    data: Text,
    /// Where the question mark is.
    query: Option<usize>,
}

fn is_path_byte(b: u8) -> bool {
    matches!(b,
        0x21 | 0x24..=0x3b | 0x3d | 0x40..=0x5f | 0x61..=0x7a | 0x7c | 0x7e
        // Not allowed by the RFC, but sent by browsers and tools in JSON.
        | b'"' | b'{' | b'}'
        | 0x80..=0xff)
}

fn is_query_byte(b: u8) -> bool {
    matches!(b, 0x21 | 0x24..=0x3b | 0x3d | 0x3f..=0x7e | 0x80..=0xff)
}

impl PathAndQuery {
    const EMPTY: PathAndQuery = PathAndQuery {
        data: Text::EMPTY,
        query: None,
    };

    fn slash() -> PathAndQuery {
        PathAndQuery {
            data: Text::Static("/"),
            query: None,
        }
    }

    /// Drops a fragment.
    fn parse(s: &[u8]) -> Result<PathAndQuery, InvalidUri> {
        match s {
            [] => return Err(InvalidUri(ErrorKind::Empty)),
            [b'*'] => {
                return Ok(PathAndQuery {
                    data: Text::Static("*"),
                    query: None,
                });
            }
            [b'/' | b'?' | b'#', ..] => {}
            _ => return Err(InvalidUri(ErrorKind::PathDoesNotStartWithSlash)),
        }
        if s.len() > MAX_LEN {
            return Err(InvalidUri(ErrorKind::TooLong));
        }
        let mut query: Option<usize> = None;
        let mut end = s.len();
        for (i, b) in s.iter().enumerate() {
            let is_allowed = match (*b, query) {
                (b'#', _) => {
                    end = i;
                    break;
                }
                (b'?', None) => {
                    query = Some(i);
                    true
                }
                (other, None) => is_path_byte(other),
                (other, Some(_)) => is_query_byte(other),
            };
            if !is_allowed {
                return Err(InvalidUri(ErrorKind::InvalidUriChar));
            }
        }
        Ok(PathAndQuery {
            data: Text::new(text_of(&s[..end])?),
            query,
        })
    }

    /// Panics if `path` is invalid.
    pub fn from_static(path: &'static str) -> PathAndQuery {
        PathAndQuery::parse(path.as_bytes()).expect("static str is not valid path")
    }

    pub fn path(&self) -> &str {
        let all = self.data.as_str();
        let path = match self.query {
            Some(at) => &all[..at],
            None => all,
        };
        if path.is_empty() { "/" } else { path }
    }

    pub fn query(&self) -> Option<&str> {
        let at = self.query?;
        Some(&self.data.as_str()[at + 1..])
    }

    pub fn as_str(&self) -> &str {
        let all = self.data.as_str();
        if all.is_empty() { "/" } else { all }
    }
}

impl PartialEq for PathAndQuery {
    fn eq(&self, other: &PathAndQuery) -> bool {
        self.data == other.data
    }
}

impl Eq for PathAndQuery {}

impl Hash for PathAndQuery {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.data.hash(state);
    }
}

impl PartialEq<&str> for PathAndQuery {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<PathAndQuery> for &str {
    fn eq(&self, other: &PathAndQuery) -> bool {
        *self == other.as_str()
    }
}

impl PartialEq<String> for PathAndQuery {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}

impl PartialOrd for PathAndQuery {
    fn partial_cmp(&self, other: &PathAndQuery) -> Option<Ordering> {
        self.as_str().partial_cmp(other.as_str())
    }
}

/// With a slash in front if there is only a query.
impl fmt::Display for PathAndQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let all = self.data.as_str();
        if !all.starts_with(['/', '*']) {
            f.write_str("/")?;
        }
        f.write_str(all)
    }
}

impl fmt::Debug for PathAndQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

// --- builder ---------------------------------------------------------------------------------

/// Puts a `Uri` together from its parts. The first error is kept until `build`.
#[derive(Debug)]
pub struct Builder {
    parts: Result<Parts, crate::Error>,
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

    pub fn scheme<T>(mut self, scheme: T) -> Builder
    where
        T: IntoPart<Scheme>,
    {
        if let Ok(parts) = &mut self.parts {
            match scheme.into_part() {
                Ok(scheme) => parts.scheme = Some(scheme),
                Err(e) => self.parts = Err(e),
            }
        }
        self
    }

    pub fn authority<T>(mut self, authority: T) -> Builder
    where
        T: IntoPart<Authority>,
    {
        if let Ok(parts) = &mut self.parts {
            match authority.into_part() {
                Ok(authority) => parts.authority = Some(authority),
                Err(e) => self.parts = Err(e),
            }
        }
        self
    }

    pub fn path_and_query<T>(mut self, path_and_query: T) -> Builder
    where
        T: IntoPart<PathAndQuery>,
    {
        if let Ok(parts) = &mut self.parts {
            match path_and_query.into_part() {
                Ok(path_and_query) => parts.path_and_query = Some(path_and_query),
                // Empty text means no path here.
                Err(e) if e.is_empty_uri() => parts.path_and_query = Some(PathAndQuery::EMPTY),
                Err(e) => self.parts = Err(e),
            }
        }
        self
    }

    pub fn build(self) -> Result<Uri, crate::Error> {
        Ok(Uri::from_parts(self.parts?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(text: &str) -> Uri {
        text.parse::<Uri>().unwrap()
    }

    #[test]
    fn forms_of_a_target() {
        let all = uri("HTTP://me:pw@Example.com:8080/a/b?c=d#e");
        assert_eq!(all.scheme_str(), Some("http"));
        assert_eq!(
            (all.host(), all.port_u16()),
            (Some("Example.com"), Some(8080))
        );
        assert_eq!((all.path(), all.query()), ("/a/b", Some("c=d")));
        assert_eq!(all.to_string(), "http://me:pw@Example.com:8080/a/b?c=d");
        assert!(all == "http://ME:pw@example.COM:8080/a/b?c=d#f");
        assert_eq!(uri("https://x").path(), "/");
        assert_eq!(uri("https://x?q").path_and_query().unwrap().as_str(), "?q");
        assert_eq!(uri("x:443").authority().unwrap().as_str(), "x:443");
        assert_eq!((uri("x:443").path(), uri("*").path()), ("", "*"));
        assert_eq!(uri("/a?").query(), Some(""));
        assert_eq!(uri("http://[::1]:80/").host(), Some("[::1]"));
        assert_eq!(uri("ws+x://y/z").scheme_str(), Some("ws+x"));
    }

    #[test]
    fn refusals() {
        for (text, why) in [
            ("", "empty string"),
            ("a/b", "invalid format"),
            ("http://", "empty string"),
            ("http:///a", "invalid format"),
            ("/a b", "invalid uri character"),
            ("/a<", "invalid uri character"),
            ("http://a:1:2/", "invalid authority"),
            ("http://a%20/", "invalid authority"),
            ("http://a@/", "invalid authority"),
            ("http://[::1/", "invalid authority"),
        ] {
            assert_eq!(text.parse::<Uri>().unwrap_err().to_string(), why, "{text}");
        }
        assert!(Uri::try_from(&b"/\xff"[..]).is_err());
        assert!(
            format!("/{}", "a".repeat(MAX_LEN - 1))
                .parse::<Uri>()
                .is_ok()
        );
        assert!(format!("/{}", "a".repeat(MAX_LEN)).parse::<Uri>().is_err());
        assert!("a".parse::<PathAndQuery>().is_err() && "a/".parse::<Authority>().is_err());
    }

    #[test]
    fn parts_go_together() {
        let mut parts = uri("/a?b").into_parts();
        parts.path_and_query = Some("/c?d".parse().unwrap());
        assert_eq!(Uri::from_parts(parts).unwrap(), "/c?d");
        let mut parts = uri("http://h/a").into_parts();
        parts.authority = None;
        assert_eq!(
            Uri::from_parts(parts).unwrap_err().to_string(),
            "authority missing"
        );
        let built = Uri::builder()
            .scheme("https")
            .authority("h")
            .path_and_query("/p")
            .build();
        assert_eq!(built.unwrap().to_string(), "https://h/p");
        assert!(
            Uri::builder()
                .authority("h")
                .path_and_query("/p")
                .build()
                .is_err()
        );
    }
}
