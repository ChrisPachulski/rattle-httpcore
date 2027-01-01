//! Writes the chunks of a body. This is `src/h1/chunk.rt` without its contracts, for cargo. `oracle/tests/twin.rs` compares the two.

/// Writes `content` as a chunk. `content` must not be empty, as an empty chunk would end the body.
pub(super) fn write_chunk(content: &[u8], out: &mut Vec<u8>) {
    write_size(content.len(), out);
    out.push(b'\r');
    out.push(b'\n');
    out.extend_from_slice(content);
    out.push(b'\r');
    out.push(b'\n');
}

/// In hexadecimal, without zeros before it.
fn write_size(size: usize, out: &mut Vec<u8>) {
    if size >= 16 {
        write_size(size / 16, out);
    }
    out.push(digit_of((size % 16) as u8));
}

fn digit_of(digit: u8) -> u8 {
    if digit < 10 { digit + b'0' } else { digit - 10 + b'A' }
}

/// Writes what comes after the last chunk, if there are no trailers.
pub(super) fn write_end(out: &mut Vec<u8>) {
    out.extend_from_slice(b"0\r\n\r\n");
}
