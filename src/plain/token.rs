//! What names of methods and headers are made of. This is `src/token.rt` without its contracts, for cargo. `oracle/tests/twin.rs` compares the two.

/// RFC 9110's tokens.
pub(crate) fn is_token(b: u8) -> bool {
    matches!(b,
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9'
        | b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+'
        | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~')
}

/// Whether it is one or more of those.
pub(crate) fn is_name(text: &[u8]) -> bool {
    if text.is_empty() {
        return false;
    }
    let mut rest = text;
    while !rest.is_empty() {
        if !is_token(rest[0]) {
            return false;
        }
        rest = &rest[1..];
    }
    true
}
