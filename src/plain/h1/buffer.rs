//! What came in. This is `src/h1/buffer.rt` without its contracts, for cargo. `oracle/tests/twin.rs` compares the two.

use crate::bytes::Bytes;

/// Bytes that came in and weren't used yet.
#[derive(Debug, Default)]
pub struct ReadBuffer {
    data: Vec<u8>,
    /// Those before this are used.
    start: usize,
}

impl ReadBuffer {
    pub fn new() -> ReadBuffer {
        ReadBuffer {
            data: Vec::new(),
            start: 0,
        }
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.data[self.start..]
    }

    pub fn len(&self) -> usize {
        self.data.len() - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn extend_from_slice(&mut self, bytes: &[u8]) {
        self.forget_used();
        self.data.extend_from_slice(bytes);
    }

    /// Room for `size` more bytes at the end. `keep` says how many of them were filled.
    pub fn space(&mut self, size: usize) -> &mut [u8] {
        self.forget_used();
        let len = self.data.len();
        self.data.resize(len + size, 0);
        &mut self.data[len..]
    }

    /// Ends what `space(size)` began: only the first `filled` bytes of it stay.
    pub fn keep(&mut self, size: usize, filled: usize) {
        let len = self.data.len() - size + filled;
        self.data.truncate(len);
    }

    fn forget_used(&mut self) {
        if self.start > 0 {
            self.data.drain(..self.start);
            self.start = 0;
        }
    }

    /// Drops the first `count` bytes.
    pub fn consume(&mut self, count: usize) {
        assert!(count <= self.len(), "more consumed than there is");
        self.start += count;
        if self.start == self.data.len() {
            self.data.clear();
            self.start = 0;
        }
    }

    /// Takes up to `limit` bytes off, without a copy if that is all.
    pub fn take(&mut self, limit: usize) -> Bytes {
        if self.start == 0 && self.data.len() <= limit {
            return Bytes::from_vec(std::mem::take(&mut self.data));
        }
        let count = self.len().min(limit);
        let taken = Bytes::copy_from_slice(&self.as_slice()[..count]);
        self.consume(count);
        taken
    }

    pub(super) fn next(&mut self) -> Option<u8> {
        let rest = self.as_slice();
        if rest.is_empty() {
            return None;
        }
        let byte = rest[0];
        self.consume(1);
        Some(byte)
    }

    /// Drops the line breaks at the front.
    pub fn skip_line_breaks(&mut self) {
        let count = self
            .as_slice()
            .iter()
            .take_while(|b| matches!(**b, b'\r' | b'\n'))
            .count();
        self.consume(count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_and_shrinks() {
        let mut buffer = ReadBuffer::new();
        buffer.extend_from_slice(b"\r\n\nabcdef");
        buffer.skip_line_breaks();
        assert_eq!(
            (buffer.next(), buffer.take(2)),
            (Some(b'a'), Bytes::from("bc"))
        );
        buffer.space(5)[..2].copy_from_slice(b"gh");
        buffer.keep(5, 2);
        assert_eq!((buffer.as_slice(), buffer.len()), (&b"defgh"[..], 5));
        assert_eq!(buffer.take(100), "defgh");
        assert!(buffer.is_empty() && buffer.next().is_none() && buffer.take(1).is_empty());
    }
}
