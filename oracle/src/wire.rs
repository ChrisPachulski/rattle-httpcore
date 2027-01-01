//! Raw bytes to the other end, and everything it sends back.

use std::future::Future;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;

use crate::wait::wait;

/// What a client does, one after the other.
#[derive(Clone, Debug)]
pub enum Step {
    Send(Vec<u8>),
    /// Gives the server the time to do all it can. In milliseconds.
    Wait(u64),
    /// Sends no more, but still reads.
    End,
}

/// What a client saw.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    /// Escaped, and without the time of `date`.
    pub text: String,
    /// No response is cut off.
    pub is_whole: bool,
    pub end: End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Closed,
    /// Nothing came for a while.
    Open,
    Failed,
}

/// Whether responses follow each other and the last one is complete.
fn is_whole(bytes: &[u8]) -> bool {
    let mut rest = bytes;
    while !rest.is_empty() {
        let Some(at) = rest.windows(4).position(|four| four == b"\r\n\r\n") else {
            return false;
        };
        let head = String::from_utf8_lossy(&rest[..at]).to_lowercase();
        rest = &rest[at + 4..];
        // An informational response, or one to a HEAD.
        if rest.is_empty() || rest.starts_with(b"HTTP/1.") {
            continue;
        }
        if b"HTTP/1.".starts_with(rest) {
            return false;
        }
        if let Some(length) = head.split("\r\ncontent-length: ").nth(1) {
            let length = length
                .split("\r\n")
                .next()
                .unwrap()
                .parse::<usize>()
                .unwrap();
            if rest.len() < length {
                return false;
            }
            rest = &rest[length..];
        } else if head.contains("transfer-encoding: chunked") {
            loop {
                let Some(at) = rest.windows(2).position(|two| two == b"\r\n") else {
                    return false;
                };
                let size = std::str::from_utf8(&rest[..at]).unwrap();
                let size = usize::from_str_radix(size, 16).unwrap();
                rest = &rest[at + 2..];
                if size == 0 {
                    // There may be trailers.
                    let end = if rest.starts_with(b"\r\n") {
                        Some(2)
                    } else {
                        rest.windows(4)
                            .position(|four| four == b"\r\n\r\n")
                            .map(|at| at + 4)
                    };
                    let Some(end) = end else {
                        return false;
                    };
                    rest = &rest[end..];
                    break;
                }
                if rest.len() < size + 2 {
                    return false;
                }
                rest = &rest[size + 2..];
            }
        } else {
            return true;
        }
    }
    true
}

/// Replaces the current time in a `date` line.
fn readable(bytes: &[u8]) -> String {
    let text = bytes.escape_ascii().to_string();
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("\\r\\ndate: ") {
        let start = at + "\\r\\ndate: ".len();
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find("\\r\\n") else {
            // Cut off, so that this is the start of any other.
            return out;
        };
        if end == 29 && rest[..end].ends_with(" GMT") {
            out.push_str("NOW");
            rest = &rest[end..];
        }
    }
    out.push_str(rest);
    out
}

/// Goes through `steps` while it reads, until nothing comes for `patience`.
pub async fn talk<Io: AsyncRead + AsyncWrite + Unpin>(
    io: Io,
    steps: &[Step],
    patience: Duration,
) -> Seen {
    let (mut reader, mut writer) = tokio::io::split(io);
    let write = async {
        for step in steps {
            match step {
                // The server may be gone already, which the reader notices.
                Step::Send(bytes) => {
                    let _ = writer.write_all(bytes).await;
                }
                Step::Wait(time) => wait(*time).await,
                Step::End => {
                    let _ = writer.shutdown().await;
                }
            }
        }
        writer
    };
    let mut all: Vec<u8> = Vec::new();
    let mut buffer = vec![0u8; 65536];
    let mut write = std::pin::pin!(write);
    let mut is_written = false;
    // Kept so that the end of the steps isn't the end of the connection.
    let mut _writer = None;
    let end = loop {
        let read = async {
            timeout(patience, reader.read(&mut buffer))
                .await
                .map_err(|_| End::Open)
        };
        tokio::select! {
            biased;
            read = read => match read {
                Ok(Ok(0)) => break End::Closed,
                Ok(Ok(count)) => all.extend_from_slice(&buffer[..count]),
                Ok(Err(_)) => break End::Failed,
                Err(end) => break end,
            },
            writer = &mut write, if !is_written => {
                is_written = true;
                _writer = Some(writer);
            }
        }
    };
    Seen {
        text: readable(&all),
        is_whole: is_whole(&all),
        end,
    }
}

/// Runs `test` with a clock that jumps ahead when there is nothing to do.
pub fn with_paused_clock<F: Future<Output = ()>>(test: F) {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    runtime
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(test);
}
