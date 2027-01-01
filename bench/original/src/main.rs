//! Times reading heads and chunked bodies: `PROGRAM WHAT ROUNDS`. A round reads 10,000 heads or 100 bodies. It prints the
//! median and the least nanoseconds of a round, and a sum of the lengths that were read, which is the same for every program.

// Each of the two builds uses a part of this.
#![allow(unused)]

use std::time::Instant;

use bytes::{Bytes, BytesMut};
use http::{HeaderMap, HeaderName, HeaderValue};
use http_body_util::{BodyExt, Empty};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn size_of(headers: &HeaderMap) -> usize {
    headers.iter().map(|(name, value)| name.as_str().len() + value.as_bytes().len()).sum()
}

fn bare_size(headers: &[httparse::Header<'_>]) -> usize {
    headers.iter().map(|header| header.name.len() + header.value.len()).sum()
}

/// The way hyper goes from httparse's parts to http's: the values are parts of the one buffer.
fn map_of(found: &[httparse::Header<'_>], all: &Bytes) -> HeaderMap {
    let mut headers = HeaderMap::with_capacity(found.len());
    for header in found {
        let name = HeaderName::from_bytes(header.name.as_bytes()).unwrap();
        headers.append(name, HeaderValue::from_maybe_shared(all.slice_ref(header.value)).unwrap());
    }
    headers
}

#[cfg(feature = "bare")]
fn once(what: &str, input: &[u8]) -> usize {
    let mut headers = [httparse::EMPTY_HEADER; 100];
    match what {
        "small" | "browser" => {
            let mut request = httparse::Request::new(&mut headers);
            assert!(request.parse(input).unwrap().is_complete());
            bare_size(request.headers)
        }
        "response" => {
            let mut response = httparse::Response::new(&mut headers);
            assert!(response.parse(input).unwrap().is_complete());
            bare_size(response.headers)
        }
        _ => {
            let (mut rest, mut sum) = (input, 0);
            loop {
                let httparse::Status::Complete((start, size)) = httparse::parse_chunk_size(rest).unwrap() else { panic!() };
                let size = size as usize;
                if size == 0 {
                    return sum;
                }
                sum += std::hint::black_box(rest[start..start + size].to_vec()).len();
                rest = &rest[start + size + 2..];
            }
        }
    }
}

#[cfg(not(feature = "bare"))]
fn once(what: &str, input: &[u8]) -> usize {
    let mut headers = [httparse::EMPTY_HEADER; 100];
    match what {
        "small" | "browser" => {
            let all = BytesMut::from(input).freeze();
            let mut found = httparse::Request::new(&mut headers);
            assert!(found.parse(&all).unwrap().is_complete());
            let mut request = http::Request::new(());
            *request.method_mut() = http::Method::from_bytes(found.method.unwrap().as_bytes()).unwrap();
            *request.uri_mut() = http::Uri::from_maybe_shared(all.slice_ref(found.path.unwrap().as_bytes())).unwrap();
            *request.headers_mut() = map_of(found.headers, &all);
            size_of(std::hint::black_box(&request).headers())
        }
        "response" => {
            let all = BytesMut::from(input).freeze();
            let mut found = httparse::Response::new(&mut headers);
            assert!(found.parse(&all).unwrap().is_complete());
            let mut response = http::Response::new(());
            *response.status_mut() = http::StatusCode::from_u16(found.code.unwrap()).unwrap();
            *response.headers_mut() = map_of(found.headers, &all);
            size_of(std::hint::black_box(&response).headers())
        }
        _ => RUNTIME.with(|runtime| {
            // hyper's decoder isn't public, so this is a client's whole exchange in memory.
            runtime.block_on(async {
                let (ours, mut theirs) = tokio::io::duplex(1 << 21);
                let input = input.to_vec();
                tokio::task::spawn_local(async move {
                    let mut request = [0; 1024];
                    assert!(theirs.read(&mut request).await.unwrap() > 0);
                    theirs.write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n").await.unwrap();
                    theirs.write_all(&input).await.unwrap();
                });
                let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(ours)).await.unwrap();
                tokio::task::spawn_local(connection);
                let mut body = sender.send_request(http::Request::new(Empty::<Bytes>::new())).await.unwrap().into_body();
                let mut sum = 0;
                while let Some(frame) = body.frame().await {
                    sum += frame.unwrap().data_ref().map_or(0, Bytes::len);
                }
                sum
            })
        }),
    }
}

thread_local! {
    static RUNTIME: tokio::runtime::LocalRuntime =
        tokio::runtime::Builder::new_current_thread().build_local(Default::default()).unwrap();
}

/// What is read, the same in every program.
pub fn input(what: &str) -> (Vec<u8>, usize) {
    let browser = "GET /docs/search?q=rattle&page=2 HTTP/1.1\r\nHost: example.test:8443\r\nConnection: close\r\n\
        User-Agent: Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36\r\n\
        Accept: text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8\r\n\
        Accept-Encoding: gzip, deflate, br, zstd\r\nAccept-Language: en-US,en;q=0.9\r\nCache-Control: max-age=0\r\n\
        Cookie: session=0123456789abcdef0123456789abcdef; theme=dark; visited=1\r\nReferer: https://example.test/docs\r\n\
        Sec-Fetch-Dest: document\r\nSec-Fetch-Mode: navigate\r\nSec-Fetch-Site: same-origin\r\nUpgrade-Insecure-Requests: 1\r\n\r\n";
    let chunks = |count: usize, size: usize| {
        let mut out: Vec<u8> = Vec::new();
        for _ in 0..count {
            out.extend_from_slice(format!("{size:X}\r\n").as_bytes());
            out.extend_from_slice(&vec![b'x'; size]);
            out.extend_from_slice(b"\r\n");
        }
        out.extend_from_slice(b"0\r\n\r\n");
        out
    };
    match what {
        "small" => (b"GET /index.html HTTP/1.1\r\nHost: example.test:8443\r\nConnection: close\r\n\r\n".to_vec(), 10_000),
        "browser" => (browser.as_bytes().to_vec(), 10_000),
        "response" => (
            b"HTTP/1.1 200 OK\r\nDate: Fri, 01 Jan 2027 00:00:00 GMT\r\nContent-Type: text/html; charset=utf-8\r\n\
            Content-Length: 5120\r\nConnection: close\r\nServer: example\r\nETag: \"0123456789abcdef\"\r\n\
            Cache-Control: public, max-age=3600\r\nVary: accept-encoding\r\nX-Request-Id: 0123456789abcdef\r\n\r\n".to_vec(),
            10_000,
        ),
        "chunks-64" => (chunks(1024, 64), 100),
        "chunks-16k" => (chunks(64, 16384), 100),
        _ => panic!("unknown: {what}"),
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let what = arguments[1].as_str();
    let rounds: usize = arguments[2].parse().expect("how many rounds");
    let (input, count) = input(what);
    let round = || {
        let mut sum = 0;
        for _ in 0..count {
            sum += once(what, input.as_slice());
        }
        sum
    };
    let sum = round();
    let mut times: Vec<u64> = Vec::new();
    for _ in 0..rounds {
        let start = Instant::now();
        let found = round();
        times.push(start.elapsed().as_nanos() as u64);
        assert!(found == sum);
    }
    times.sort();
    println!("{} {} {sum}", times[rounds / 2], times[0]);
}
