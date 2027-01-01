//! Header names. This is `src/header/name.rt` without its contracts, for cargo. `oracle/tests/twin.rs` compares the two.

use std::borrow::Borrow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use crate::bytes::Bytes;
use crate::token::is_name;
use crate::text::Text;

/// A header's name, in lower case.
#[derive(Clone, PartialEq, Eq)]
pub struct HeaderName(Repr);

/// A name of the table below is always `Standard`, so that two equal names have equal forms.
#[derive(Clone, PartialEq, Eq)]
enum Repr {
    Standard(u8),
    Other(Text),
}

/// Longer names are refused.
const MAX_LEN: usize = 65535;

macro_rules! names {
    ($($at:literal $constant:ident $name:literal;)*) => {
        $(pub const $constant: HeaderName = HeaderName(Repr::Standard($at));)*

        /// In the order of the numbers in `Repr::Standard`.
        static NAMES: &[&str] = &[$($name),*];

        const fn standard_const(name: &str) -> Option<u8> {
            $(
                if same(name, $name) {
                    return Some($at);
                }
            )*
            None
        }
    };
}

const fn same(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

names! {
    0 ACCEPT "accept";
    1 ACCEPT_CHARSET "accept-charset";
    2 ACCEPT_ENCODING "accept-encoding";
    3 ACCEPT_LANGUAGE "accept-language";
    4 ACCEPT_RANGES "accept-ranges";
    5 ACCESS_CONTROL_ALLOW_CREDENTIALS "access-control-allow-credentials";
    6 ACCESS_CONTROL_ALLOW_HEADERS "access-control-allow-headers";
    7 ACCESS_CONTROL_ALLOW_METHODS "access-control-allow-methods";
    8 ACCESS_CONTROL_ALLOW_ORIGIN "access-control-allow-origin";
    9 ACCESS_CONTROL_EXPOSE_HEADERS "access-control-expose-headers";
    10 ACCESS_CONTROL_MAX_AGE "access-control-max-age";
    11 ACCESS_CONTROL_REQUEST_HEADERS "access-control-request-headers";
    12 ACCESS_CONTROL_REQUEST_METHOD "access-control-request-method";
    13 AGE "age";
    14 ALLOW "allow";
    15 ALT_SVC "alt-svc";
    16 AUTHORIZATION "authorization";
    17 CACHE_CONTROL "cache-control";
    18 CACHE_STATUS "cache-status";
    19 CDN_CACHE_CONTROL "cdn-cache-control";
    20 CONNECTION "connection";
    21 CONTENT_DISPOSITION "content-disposition";
    22 CONTENT_ENCODING "content-encoding";
    23 CONTENT_LANGUAGE "content-language";
    24 CONTENT_LENGTH "content-length";
    25 CONTENT_LOCATION "content-location";
    26 CONTENT_RANGE "content-range";
    27 CONTENT_SECURITY_POLICY "content-security-policy";
    28 CONTENT_SECURITY_POLICY_REPORT_ONLY "content-security-policy-report-only";
    29 CONTENT_TYPE "content-type";
    30 COOKIE "cookie";
    31 DNT "dnt";
    32 DATE "date";
    33 ETAG "etag";
    34 EXPECT "expect";
    35 EXPIRES "expires";
    36 FORWARDED "forwarded";
    37 FROM "from";
    38 HOST "host";
    39 IF_MATCH "if-match";
    40 IF_MODIFIED_SINCE "if-modified-since";
    41 IF_NONE_MATCH "if-none-match";
    42 IF_RANGE "if-range";
    43 IF_UNMODIFIED_SINCE "if-unmodified-since";
    44 LAST_MODIFIED "last-modified";
    45 LINK "link";
    46 LOCATION "location";
    47 MAX_FORWARDS "max-forwards";
    48 ORIGIN "origin";
    49 PRAGMA "pragma";
    50 PROXY_AUTHENTICATE "proxy-authenticate";
    51 PROXY_AUTHORIZATION "proxy-authorization";
    52 PUBLIC_KEY_PINS "public-key-pins";
    53 PUBLIC_KEY_PINS_REPORT_ONLY "public-key-pins-report-only";
    54 RANGE "range";
    55 REFERER "referer";
    56 REFERRER_POLICY "referrer-policy";
    57 REFRESH "refresh";
    58 RETRY_AFTER "retry-after";
    59 SEC_WEBSOCKET_ACCEPT "sec-websocket-accept";
    60 SEC_WEBSOCKET_EXTENSIONS "sec-websocket-extensions";
    61 SEC_WEBSOCKET_KEY "sec-websocket-key";
    62 SEC_WEBSOCKET_PROTOCOL "sec-websocket-protocol";
    63 SEC_WEBSOCKET_VERSION "sec-websocket-version";
    64 SERVER "server";
    65 SET_COOKIE "set-cookie";
    66 STRICT_TRANSPORT_SECURITY "strict-transport-security";
    67 TE "te";
    68 TRAILER "trailer";
    69 TRANSFER_ENCODING "transfer-encoding";
    70 USER_AGENT "user-agent";
    71 UPGRADE "upgrade";
    72 UPGRADE_INSECURE_REQUESTS "upgrade-insecure-requests";
    73 VARY "vary";
    74 VIA "via";
    75 WARNING "warning";
    76 WWW_AUTHENTICATE "www-authenticate";
    77 X_CONTENT_TYPE_OPTIONS "x-content-type-options";
    78 X_DNS_PREFETCH_CONTROL "x-dns-prefetch-control";
    79 X_FRAME_OPTIONS "x-frame-options";
    80 X_XSS_PROTECTION "x-xss-protection";
}

/// The number of a name in any case.
fn standard(name: &[u8]) -> Option<u8> {
    let (start, end) = starting_with((*name.first()?).to_ascii_lowercase());
    for at in start..end {
        let known = NAMES[at].as_bytes();
        if known.len() == name.len() && known.eq_ignore_ascii_case(name) {
            return Some(at as u8);
        }
    }
    None
}

/// Where the names with this first letter are in `NAMES`. A test looks up every name.
fn starting_with(letter: u8) -> (usize, usize) {
    match letter {
        b'a' => (0, 17),
        b'c' => (17, 31),
        b'd' => (31, 33),
        b'e' => (33, 36),
        b'f' => (36, 38),
        b'h' => (38, 39),
        b'i' => (39, 44),
        b'l' => (44, 47),
        b'm' => (47, 48),
        b'o' => (48, 49),
        b'p' => (49, 54),
        b'r' => (54, 59),
        b's' => (59, 67),
        b't' => (67, 70),
        b'u' => (70, 73),
        b'v' => (73, 75),
        b'w' => (75, 77),
        b'x' => (77, 81),
        _ => (0, 0),
    }
}

impl HeaderName {
    /// Upper case letters become lower case.
    pub fn from_bytes(name: &[u8]) -> Result<HeaderName, InvalidHeaderName> {
        if name.len() > MAX_LEN || !is_name(name) {
            return Err(InvalidHeaderName(()));
        }
        if let Some(at) = standard(name) {
            return Ok(HeaderName(Repr::Standard(at)));
        }
        match std::str::from_utf8(name) {
            Ok(text) if name.iter().any(|b| b.is_ascii_uppercase()) => Ok(HeaderName(Repr::Other(
                Text::new(text.to_ascii_lowercase().as_str()),
            ))),
            Ok(text) => Ok(HeaderName(Repr::Other(Text::new(text)))),
            Err(_) => Err(InvalidHeaderName(())),
        }
    }

    /// Refuses upper case letters.
    pub fn from_lowercase(name: &[u8]) -> Result<HeaderName, InvalidHeaderName> {
        if name.iter().any(|b| b.is_ascii_uppercase()) {
            return Err(InvalidHeaderName(()));
        }
        HeaderName::from_bytes(name)
    }

    /// Panics if `name` isn't a header's name in lower case, at build time in a constant.
    pub const fn from_static(name: &'static str) -> HeaderName {
        if let Some(at) = standard_const(name) {
            return HeaderName(Repr::Standard(at));
        }
        let bytes = name.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if !is_lowercase_token(bytes[i]) {
                panic!("HeaderName::from_static with invalid bytes");
            }
            i += 1;
        }
        if bytes.is_empty() || bytes.len() > MAX_LEN {
            panic!("HeaderName::from_static with invalid bytes");
        }
        HeaderName(Repr::Other(Text::Static(name)))
    }

    pub fn as_str(&self) -> &str {
        match &self.0 {
            Repr::Standard(at) => NAMES[*at as usize],
            Repr::Other(name) => name.as_str(),
        }
    }

    pub(super) fn into_bytes(self) -> Bytes {
        match &self.0 {
            Repr::Standard(at) => Bytes::from_static(NAMES[*at as usize].as_bytes()),
            Repr::Other(Text::Static(name)) => Bytes::from_static(name.as_bytes()),
            Repr::Other(name) => Bytes::copy_from_slice(name.as_str().as_bytes()),
        }
    }
}

const fn is_lowercase_token(b: u8) -> bool {
    matches!(b,
        b'a'..=b'z' | b'0'..=b'9'
        | b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+'
        | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~')
}

impl Hash for HeaderName {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl PartialOrd for HeaderName {
    fn partial_cmp(&self, other: &HeaderName) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HeaderName {
    fn cmp(&self, other: &HeaderName) -> std::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl AsRef<str> for HeaderName {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<[u8]> for HeaderName {
    fn as_ref(&self) -> &[u8] {
        self.as_str().as_bytes()
    }
}

impl Borrow<str> for HeaderName {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Debug for HeaderName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl fmt::Display for HeaderName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_str(), f)
    }
}

impl From<&HeaderName> for HeaderName {
    fn from(name: &HeaderName) -> HeaderName {
        name.clone()
    }
}

impl FromStr for HeaderName {
    type Err = InvalidHeaderName;

    fn from_str(name: &str) -> Result<HeaderName, InvalidHeaderName> {
        HeaderName::from_bytes(name.as_bytes())
    }
}

macro_rules! try_from {
    ($($ty:ty, $name:ident => $bytes:expr;)*) => {
        $(
            impl TryFrom<$ty> for HeaderName {
                type Error = InvalidHeaderName;

                fn try_from($name: $ty) -> Result<HeaderName, InvalidHeaderName> {
                    HeaderName::from_bytes($bytes)
                }
            }
        )*
    };
}

try_from! {
    &str, name => name.as_bytes();
    &String, name => name.as_bytes();
    String, name => name.as_bytes();
    &[u8], name => name;
    Vec<u8>, name => name.as_slice();
}

impl PartialEq<&HeaderName> for HeaderName {
    fn eq(&self, other: &&HeaderName) -> bool {
        *self == **other
    }
}

impl PartialEq<HeaderName> for &HeaderName {
    fn eq(&self, other: &HeaderName) -> bool {
        **self == *other
    }
}

/// In any case, as in the `http` crate.
impl PartialEq<&str> for HeaderName {
    fn eq(&self, other: &&str) -> bool {
        self.as_str().eq_ignore_ascii_case(other)
    }
}

impl PartialEq<HeaderName> for &str {
    fn eq(&self, other: &HeaderName) -> bool {
        other.as_str().eq_ignore_ascii_case(self)
    }
}

/// Stands for `PartialEq<str>`, which Rattle has no way to say.
impl PartialEq<&str> for &HeaderName {
    fn eq(&self, other: &&str) -> bool {
        self.as_str().eq_ignore_ascii_case(other)
    }
}

pub struct InvalidHeaderName(());

impl fmt::Debug for InvalidHeaderName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InvalidHeaderName")
    }
}

impl fmt::Display for InvalidHeaderName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid HTTP header name")
    }
}

impl std::error::Error for InvalidHeaderName {}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");
    const VARY_AGAIN: HeaderName = HeaderName::from_static("vary");

    #[test]
    fn every_way_to_a_name_gives_the_same() {
        for (i, name) in NAMES.iter().enumerate() {
            let parsed = HeaderName::from_bytes(name.to_ascii_uppercase().as_bytes()).unwrap();
            assert!(parsed.0 == Repr::Standard(i as u8));
            assert_eq!(HeaderName::from_static(name), parsed);
            assert_eq!(parsed.as_str(), *name);
        }
        assert_eq!(VARY_AGAIN, VARY);
        assert_eq!("X-Request-Id".parse::<HeaderName>().unwrap(), REQUEST_ID);
        assert!(REQUEST_ID == "X-REQUEST-ID");
    }

    #[test]
    fn refuses_what_is_no_token() {
        for bad in [&b""[..], b"a b", b"a:", b"\xff", b"a\n", b"\x00"] {
            assert!(HeaderName::from_bytes(bad).is_err());
        }
        assert!(HeaderName::from_lowercase(b"Accept").is_err());
        assert!(HeaderName::from_bytes(vec![b'a'; MAX_LEN].as_slice()).is_ok());
        assert!(HeaderName::from_bytes(vec![b'a'; MAX_LEN + 1].as_slice()).is_err());
    }
}
