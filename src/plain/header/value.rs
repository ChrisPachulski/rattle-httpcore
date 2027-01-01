//! Header values. This is `src/header/value.rt` without its contracts, for cargo. `oracle/tests/twin.rs` compares the two.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use super::HeaderName;
use crate::bytes::Bytes;

/// A header's value: any bytes but control characters, and tabs.
#[derive(Clone)]
pub struct HeaderValue {
    bytes: Bytes,
    is_sensitive: bool,
}

const fn is_visible(b: u8) -> bool {
    b >= 32 && b < 127 || b == b'\t'
}

pub(crate) const fn is_valid(b: u8) -> bool {
    b >= 32 && b != 127 || b == b'\t'
}

impl HeaderValue {
    /// Panics unless all of `value` is visible ASCII, at build time in a constant.
    pub const fn from_static(value: &'static str) -> HeaderValue {
        let bytes = value.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if !is_visible(bytes[i]) {
                panic!("HeaderValue::from_static with invalid bytes");
            }
            i += 1;
        }
        HeaderValue {
            bytes: Bytes::from_static(bytes),
            is_sensitive: false,
        }
    }

    /// Fails unless all of it is visible ASCII.
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(value: &str) -> Result<HeaderValue, InvalidHeaderValue> {
        from_text(value)
    }

    pub fn from_name(name: HeaderName) -> HeaderValue {
        HeaderValue::from(name)
    }

    /// Takes any bytes but control characters, and tabs.
    pub fn from_bytes(value: &[u8]) -> Result<HeaderValue, InvalidHeaderValue> {
        check(value)?;
        Ok(HeaderValue {
            bytes: Bytes::copy_from_slice(value),
            is_sensitive: false,
        })
    }

    /// Without a copy. The `http` crate takes any type here, and avoids the copy if it is `Bytes`.
    pub fn from_maybe_shared(value: Bytes) -> Result<HeaderValue, InvalidHeaderValue> {
        check(value.as_slice())?;
        Ok(HeaderValue {
            bytes: value,
            is_sensitive: false,
        })
    }

    /// Fails unless all of it is visible ASCII.
    pub fn to_str(&self) -> Result<&str, ToStrError> {
        let bytes = self.bytes.as_slice();
        if !bytes.iter().all(|b| is_visible(*b)) {
            return Err(ToStrError(()));
        }
        std::str::from_utf8(bytes).map_err(|_| ToStrError(()))
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.as_slice()
    }

    /// A sensitive value shows as `Sensitive` when it is printed.
    pub fn set_sensitive(&mut self, is_sensitive: bool) {
        self.is_sensitive = is_sensitive;
    }

    pub fn is_sensitive(&self) -> bool {
        self.is_sensitive
    }
}

fn check(value: &[u8]) -> Result<(), InvalidHeaderValue> {
    let mut rest = value;
    while !rest.is_empty() {
        if !is_valid(rest[0]) {
            return Err(InvalidHeaderValue(()));
        }
        rest = &rest[1..];
    }
    Ok(())
}

fn check_text(value: &str) -> Result<(), InvalidHeaderValue> {
    let mut rest = value.as_bytes();
    while !rest.is_empty() {
        if !is_visible(rest[0]) {
            return Err(InvalidHeaderValue(()));
        }
        rest = &rest[1..];
    }
    Ok(())
}

fn from_text(value: &str) -> Result<HeaderValue, InvalidHeaderValue> {
    check_text(value)?;
    Ok(HeaderValue {
        bytes: Bytes::copy_from_slice(value.as_bytes()),
        is_sensitive: false,
    })
}

impl AsRef<[u8]> for HeaderValue {
    fn as_ref(&self) -> &[u8] {
        self.bytes.as_slice()
    }
}

impl fmt::Debug for HeaderValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_sensitive {
            return f.write_str("Sensitive");
        }
        f.write_str("\"")?;
        for b in self.as_bytes() {
            if *b == b'"' {
                f.write_str("\\\"")?;
            } else if is_visible(*b) {
                write!(f, "{}", *b as char)?;
            } else {
                write!(f, "\\x{:x}", *b)?;
            }
        }
        f.write_str("\"")
    }
}

impl From<HeaderName> for HeaderValue {
    fn from(name: HeaderName) -> HeaderValue {
        HeaderValue {
            bytes: name.into_bytes(),
            is_sensitive: false,
        }
    }
}

impl From<&HeaderValue> for HeaderValue {
    fn from(value: &HeaderValue) -> HeaderValue {
        value.clone()
    }
}

macro_rules! from_integer {
    ($($ty:ident)*) => {
        $(
            impl From<$ty> for HeaderValue {
                fn from(number: $ty) -> HeaderValue {
                    HeaderValue { bytes: Bytes::from(number.to_string()), is_sensitive: false }
                }
            }
        )*
    };
}

from_integer!(u16 i16 u32 i32 u64 i64 usize isize);

impl FromStr for HeaderValue {
    type Err = InvalidHeaderValue;

    fn from_str(value: &str) -> Result<HeaderValue, InvalidHeaderValue> {
        from_text(value)
    }
}

impl TryFrom<&str> for HeaderValue {
    type Error = InvalidHeaderValue;

    fn try_from(value: &str) -> Result<HeaderValue, InvalidHeaderValue> {
        from_text(value)
    }
}

impl TryFrom<&String> for HeaderValue {
    type Error = InvalidHeaderValue;

    fn try_from(value: &String) -> Result<HeaderValue, InvalidHeaderValue> {
        from_text(value.as_str())
    }
}

impl TryFrom<&[u8]> for HeaderValue {
    type Error = InvalidHeaderValue;

    fn try_from(value: &[u8]) -> Result<HeaderValue, InvalidHeaderValue> {
        HeaderValue::from_bytes(value)
    }
}

impl TryFrom<String> for HeaderValue {
    type Error = InvalidHeaderValue;

    fn try_from(value: String) -> Result<HeaderValue, InvalidHeaderValue> {
        check_text(value.as_str())?;
        Ok(HeaderValue {
            bytes: Bytes::from(value),
            is_sensitive: false,
        })
    }
}

impl TryFrom<Vec<u8>> for HeaderValue {
    type Error = InvalidHeaderValue;

    fn try_from(value: Vec<u8>) -> Result<HeaderValue, InvalidHeaderValue> {
        HeaderValue::from_maybe_shared(Bytes::from(value))
    }
}

impl PartialEq for HeaderValue {
    fn eq(&self, other: &HeaderValue) -> bool {
        self.bytes == other.bytes
    }
}

impl Eq for HeaderValue {}

impl PartialOrd for HeaderValue {
    fn partial_cmp(&self, other: &HeaderValue) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HeaderValue {
    fn cmp(&self, other: &HeaderValue) -> std::cmp::Ordering {
        self.bytes.cmp(&other.bytes)
    }
}

impl Hash for HeaderValue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.bytes.hash(state);
    }
}

impl PartialEq<&HeaderValue> for HeaderValue {
    fn eq(&self, other: &&HeaderValue) -> bool {
        *self == **other
    }
}

impl PartialEq<HeaderValue> for &HeaderValue {
    fn eq(&self, other: &HeaderValue) -> bool {
        **self == *other
    }
}

impl PartialEq<&str> for HeaderValue {
    fn eq(&self, other: &&str) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl PartialEq<HeaderValue> for &str {
    fn eq(&self, other: &HeaderValue) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

/// Stands for `PartialEq<str>`, which Rattle has no way to say.
impl PartialEq<&str> for &HeaderValue {
    fn eq(&self, other: &&str) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl PartialEq<&[u8]> for HeaderValue {
    fn eq(&self, other: &&[u8]) -> bool {
        self.as_bytes() == *other
    }
}

impl PartialEq<String> for HeaderValue {
    fn eq(&self, other: &String) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl PartialEq<&String> for HeaderValue {
    fn eq(&self, other: &&String) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl PartialEq<HeaderValue> for String {
    fn eq(&self, other: &HeaderValue) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

pub struct InvalidHeaderValue(());

impl fmt::Debug for InvalidHeaderValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InvalidHeaderValue")
    }
}

impl fmt::Display for InvalidHeaderValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("failed to parse header value")
    }
}

impl std::error::Error for InvalidHeaderValue {}

pub struct ToStrError(());

impl fmt::Debug for ToStrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ToStrError { _priv: () }")
    }
}

impl fmt::Display for ToStrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("failed to convert header to a str")
    }
}

impl std::error::Error for ToStrError {}

#[cfg(test)]
mod tests {
    use super::*;

    const DENY: HeaderValue = HeaderValue::from_static("DENY");

    #[test]
    fn accepts_visible_and_opaque_bytes() {
        assert_eq!(DENY.to_str().unwrap(), "DENY");
        let opaque = HeaderValue::from_bytes(b"caf\xc3\xa9").unwrap();
        assert!(opaque.to_str().is_err() && HeaderValue::from_str("caf\u{e9}").is_err());
        assert_eq!(format!("{:?}", opaque), "\"caf\\xc3\\xa9\"");
        for bad in [&b"\r"[..], b"\n", b"\0", b"\x7f", b"\x1f"] {
            assert!(HeaderValue::from_bytes(bad).is_err());
        }
        assert_eq!(HeaderValue::from(u64::MAX), "18446744073709551615");
        assert_eq!(HeaderValue::from(-5i32), "-5");
        assert!(&DENY == "DENY" && DENY == "DENY".to_string());
        let mut secret = DENY;
        secret.set_sensitive(true);
        assert_eq!(format!("{:?}", secret), "Sensitive");
    }
}
