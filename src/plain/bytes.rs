//! Shared bytes. This is `src/bytes.rt` without its contracts, for cargo. `oracle/tests/twin.rs` compares the two.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::{Bound, Deref, RangeBounds};
use std::sync::Arc;

/// Bytes that are cheap to clone and to cut, as `bytes::Bytes`.
#[derive(Clone)]
pub struct Bytes(Repr);

#[derive(Clone)]
enum Repr {
    Static(&'static [u8]),
    /// A part of a shared buffer: from the first index up to the second.
    Shared(Arc<Vec<u8>>, usize, usize),
}

impl Bytes {
    pub const fn new() -> Bytes {
        Bytes(Repr::Static(&[]))
    }

    pub const fn from_static(bytes: &'static [u8]) -> Bytes {
        Bytes(Repr::Static(bytes))
    }

    pub fn copy_from_slice(bytes: &[u8]) -> Bytes {
        Bytes::from_vec(bytes.to_vec())
    }

    /// Without a copy.
    pub(crate) fn from_vec(bytes: Vec<u8>) -> Bytes {
        let end = bytes.len();
        Bytes(Repr::Shared(Arc::new(bytes), 0, end))
    }

    /// The bytes as a slice. `Deref` gives the same.
    pub fn as_slice(&self) -> &[u8] {
        match &self.0 {
            Repr::Static(bytes) => bytes,
            Repr::Shared(bytes, start, end) => &bytes.as_slice()[*start..*end],
        }
    }

    pub fn len(&self) -> usize {
        match &self.0 {
            Repr::Static(bytes) => bytes.len(),
            Repr::Shared(_, start, end) => *end - *start,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn to_vec(&self) -> Vec<u8> {
        self.as_slice().to_vec()
    }

    /// A part of this, without a copy. Panics if it is out of range.
    pub fn slice<R: RangeBounds<usize>>(&self, range: R) -> Bytes {
        let len = self.len();
        let from = match range.start_bound() {
            Bound::Included(n) => *n,
            Bound::Excluded(n) => *n + 1,
            Bound::Unbounded => 0,
        };
        let to = match range.end_bound() {
            Bound::Included(n) => *n + 1,
            Bound::Excluded(n) => *n,
            Bound::Unbounded => len,
        };
        assert!(
            from <= to,
            "range start must not be greater than end: {} <= {}",
            from,
            to
        );
        assert!(to <= len, "range end out of bounds: {} <= {}", to, len);
        self.part(from, to)
    }

    fn part(&self, from: usize, to: usize) -> Bytes {
        match &self.0 {
            Repr::Static(bytes) => Bytes(Repr::Static(&bytes[from..to])),
            Repr::Shared(bytes, start, _) => {
                Bytes(Repr::Shared(bytes.clone(), *start + from, *start + to))
            }
        }
    }

    /// Takes the first `at` bytes off and gives them.
    pub fn split_to(&mut self, at: usize) -> Bytes {
        let len = self.len();
        assert!(at <= len, "split_to out of bounds: {} <= {}", at, len);
        let head = self.part(0, at);
        *self = self.part(at, len);
        head
    }

    /// Takes everything from `at` on off and gives it.
    pub fn split_off(&mut self, at: usize) -> Bytes {
        let len = self.len();
        assert!(at <= len, "split_off out of bounds: {} <= {}", at, len);
        let tail = self.part(at, len);
        *self = self.part(0, at);
        tail
    }

    pub fn truncate(&mut self, len: usize) {
        if len < self.len() {
            *self = self.part(0, len);
        }
    }

    pub fn clear(&mut self) {
        *self = Bytes::new();
    }
}

impl Default for Bytes {
    fn default() -> Bytes {
        Bytes::new()
    }
}

impl Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl From<Vec<u8>> for Bytes {
    fn from(bytes: Vec<u8>) -> Bytes {
        Bytes::from_vec(bytes)
    }
}

impl From<String> for Bytes {
    fn from(text: String) -> Bytes {
        Bytes::from(text.into_bytes())
    }
}

impl From<&'static [u8]> for Bytes {
    fn from(bytes: &'static [u8]) -> Bytes {
        Bytes::from_static(bytes)
    }
}

impl From<&'static str> for Bytes {
    fn from(text: &'static str) -> Bytes {
        Bytes::from_static(text.as_bytes())
    }
}

impl From<Box<[u8]>> for Bytes {
    fn from(bytes: Box<[u8]>) -> Bytes {
        Bytes::from(bytes.into_vec())
    }
}

impl From<Cow<'static, [u8]>> for Bytes {
    fn from(bytes: Cow<'static, [u8]>) -> Bytes {
        match bytes {
            Cow::Borrowed(bytes) => Bytes::from_static(bytes),
            Cow::Owned(bytes) => Bytes::from(bytes),
        }
    }
}

impl From<Cow<'static, str>> for Bytes {
    fn from(text: Cow<'static, str>) -> Bytes {
        match text {
            Cow::Borrowed(text) => Bytes::from_static(text.as_bytes()),
            Cow::Owned(text) => Bytes::from(text),
        }
    }
}

/// Without a copy if this is all of a buffer that nothing else uses.
impl From<Bytes> for Vec<u8> {
    fn from(bytes: Bytes) -> Vec<u8> {
        match bytes.0 {
            Repr::Static(bytes) => bytes.to_vec(),
            Repr::Shared(bytes, start, end) => match Arc::try_unwrap(bytes) {
                Ok(mut all) => {
                    all.truncate(end);
                    if start > 0 {
                        all.drain(..start);
                    }
                    all
                }
                Err(shared) => shared.as_slice()[start..end].to_vec(),
            },
        }
    }
}

impl FromIterator<u8> for Bytes {
    fn from_iter<I: IntoIterator<Item = u8>>(bytes: I) -> Bytes {
        Bytes::from(bytes.into_iter().collect::<Vec<u8>>())
    }
}

impl PartialEq for Bytes {
    fn eq(&self, other: &Bytes) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for Bytes {}

impl PartialOrd for Bytes {
    fn partial_cmp(&self, other: &Bytes) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Bytes {
    fn cmp(&self, other: &Bytes) -> Ordering {
        self.as_slice().cmp(other.as_slice())
    }
}

impl Hash for Bytes {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_slice().hash(state);
    }
}

impl PartialEq<&[u8]> for Bytes {
    fn eq(&self, other: &&[u8]) -> bool {
        self.as_slice() == *other
    }
}

impl<const N: usize> PartialEq<&[u8; N]> for Bytes {
    fn eq(&self, other: &&[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialEq<&str> for Bytes {
    fn eq(&self, other: &&str) -> bool {
        self.as_slice() == other.as_bytes()
    }
}

impl PartialEq<Vec<u8>> for Bytes {
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialEq<String> for Bytes {
    fn eq(&self, other: &String) -> bool {
        self.as_slice() == other.as_bytes()
    }
}

/// As a byte string literal.
impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("b\"")?;
        for b in self.as_slice() {
            match *b {
                b'\n' => f.write_str("\\n")?,
                b'\r' => f.write_str("\\r")?,
                b'\t' => f.write_str("\\t")?,
                b'\\' => f.write_str("\\\\")?,
                b'"' => f.write_str("\\\"")?,
                b'\0' => f.write_str("\\0")?,
                0x20..=0x7e => write!(f, "{}", *b as char)?,
                other => write!(f, "\\x{:02x}", other)?,
            }
        }
        f.write_str("\"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_share_and_split() {
        let mut all = Bytes::from("hello world".to_string());
        assert_eq!(all.slice(..5), "hello");
        assert_eq!(all.slice(6..), &b"world"[..]);
        let head = all.split_to(6);
        assert_eq!(head, "hello ");
        assert_eq!(all, "world");
        let tail = all.split_off(3);
        assert_eq!((all.as_slice(), tail.as_slice()), (&b"wor"[..], &b"ld"[..]));
        all.truncate(1);
        assert_eq!(Vec::<u8>::from(all), b"w".to_vec());
        assert_eq!(
            Vec::<u8>::from(Bytes::from(vec![1u8, 2, 3])),
            vec![1u8, 2, 3]
        );
    }

    #[test]
    fn debug_is_a_literal() {
        let bytes = Bytes::from_static(b"a\"\\\r\n\x00\x7f\xff");
        assert_eq!(format!("{:?}", bytes), "b\"a\\\"\\\\\\r\\n\\0\\x7f\\xff\"");
    }
}
