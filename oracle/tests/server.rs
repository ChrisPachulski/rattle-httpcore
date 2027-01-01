//! What a server takes requests for: hyper's against the head reader and the decoder, on several requests in a row.
//! If the two cut the same bytes into other requests, one could be smuggled past the other.

use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::{BodyExt, Empty};
use hyper_util::rt::TokioIo;
use oracle_httpcore::random::{Random, scaled, seed};
use oracle_httpcore::wire::{Step, talk, with_paused_clock};
use rattle_httpcore::h1::{Decoded, Decoder, HeadReader, ReadBuffer};

/// The requests that hyper's server hands out, each as text.
async fn with_hyper(pieces: &[Vec<u8>]) -> Vec<String> {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let log = seen.clone();
    let service = hyper::service::service_fn(move |request: http::Request<hyper::body::Incoming>| {
        let log = log.clone();
        async move {
            let (head, body) = request.into_parts();
            let body = match body.collect().await {
                Ok(all) => {
                    let trailers = format!("{:?}", all.trailers());
                    format!("{:?} {trailers}", all.to_bytes())
                }
                Err(_) => "broken".to_string(),
            };
            let text = format!("{} {} {:?} {:?} {body}", head.method, head.uri, head.version, head.headers);
            log.lock().unwrap().push(text);
            Ok::<_, Infallible>(http::Response::new(Empty::<bytes::Bytes>::new()))
        }
    });
    let running = tokio::spawn(async move {
        let _ = hyper::server::conn::http1::Builder::new()
            .half_close(true)
            .serve_connection(TokioIo::new(ours), service)
            .await;
    });
    let mut steps: Vec<Step> = Vec::new();
    for piece in pieces {
        steps.push(Step::Send(piece.clone()));
        steps.push(Step::Wait(1));
    }
    steps.push(Step::End);
    talk(theirs, &steps, Duration::from_millis(50)).await;
    let _ = tokio::time::timeout(Duration::from_millis(50), running).await;
    let seen = seen.lock().unwrap().clone();
    seen
}

/// The same with rattle_httpcore.
fn with_core(pieces: &[Vec<u8>]) -> Vec<String> {
    let mut seen = Vec::new();
    let mut input = ReadBuffer::new();
    let mut pieces = pieces.iter();
    let mut heads = HeadReader::new();
    loop {
        let head = loop {
            match heads.request(&mut input) {
                Ok(Some(head)) => break head,
                Err(_) => return seen,
                Ok(None) => match pieces.next() {
                    Some(piece) => input.extend_from_slice(piece),
                    None => return seen,
                },
            }
        };
        let mut decoder = Decoder::new(head.framing);
        let mut data: Vec<u8> = Vec::new();
        let mut trailers = None;
        let mut is_broken = false;
        while !decoder.is_end() && !is_broken {
            match decoder.decode(&mut input, pieces.len() == 0) {
                Ok(Decoded::Data(more)) => data.extend_from_slice(more.as_slice()),
                Ok(Decoded::Trailers(more)) => trailers = Some(more),
                Ok(Decoded::End) => {}
                Ok(Decoded::NeedsMore) => input.extend_from_slice(pieces.next().unwrap()),
                Err(_) => is_broken = true,
            }
        }
        let body = if is_broken { "broken".to_string() } else { format!("{:?} {trailers:?}", bytes::Bytes::from(data)) };
        let parts = head.parts;
        seen.push(format!("{} {} {:?} {:?} {body}", parts.method, parts.uri, parts.version, parts.headers));
        if is_broken || !head.keep_alive {
            return seen;
        }
    }
}

#[test]
fn requests_in_a_row() {
    const STARTS: [&str; 7] =
        ["GET /a HTTP/1.1", "POST /b HTTP/1.1", "POST /b HTTP/1.1", "PUT /c?d HTTP/1.1", "POST /b HTTP/1.0", "QUERY * HTTP/1.1", "GET  /a HTTP/1.1"];
    const LINES: [&str; 26] = [
        "content-length: 5",
        "Content-Length: 5",
        "content-length: 05",
        "content-length: 3",
        "content-length: 0",
        "content-length: 5, 5",
        "content-length: +5",
        "content-length: 18446744073709551615",
        "content-length : 5",
        "transfer-encoding: chunked",
        "Transfer-Encoding: Chunked",
        "transfer-encoding:\t chunked \t",
        "transfer-encoding: gzip, chunked",
        "transfer-encoding: chunked, gzip",
        "transfer-encoding: chunked,",
        "transfer-encoding: xchunked",
        "transfer-encoding: identity",
        "connection: close",
        "connection: keep-alive",
        "connection: x, Close",
        "expect: 100-continue",
        "host: a",
        "x-a: b",
        "x-a: \u{e9}",
        " content-length: 5",
        "trailer: x",
    ];
    const BODIES: [&str; 12] = [
        "",
        "",
        "hello",
        "abc",
        "5\r\nhello\r\n0\r\n\r\n",
        "5\r\nhello\r\n0\r\n\r\n",
        "3;x=y\r\nabc\r\n2 \r\nde\r\n0\r\nx-t: 1\r\nx-t: 2\r\n\r\n",
        "5\r\nhello\r\n0\r\n\n",
        "5\r\nhello\r\n0\r\nx: y\n\n",
        "5\nhello\n0\n\n",
        "0x5\r\nhello\r\n0\r\n\r\n",
        "fffffffffffffffff\r\n",
    ];
    with_paused_clock(async {
        let seed = seed(6);
        let mut random = Random::new(seed);
        let count = scaled(60_000);
        let (mut requests, mut with_body, mut none) = (0, 0, 0);
        for _ in 0..count {
            let mut text: Vec<u8> = Vec::new();
            for _ in 0..1 + random.below(3) {
                text.extend_from_slice(random.pick(&STARTS).as_bytes());
                let end = if random.one_in(12) { "\n" } else { "\r\n" };
                text.extend_from_slice(end.as_bytes());
                for _ in 0..random.below(4) {
                    text.extend_from_slice(random.pick(&LINES).as_bytes());
                    text.extend_from_slice(end.as_bytes());
                }
                text.extend_from_slice(end.as_bytes());
                text.extend_from_slice(random.pick(&BODIES).as_bytes());
            }
            if random.one_in(4) {
                random.damage(&mut text, b"\r\n :;0129aHT/.\0\xff");
            }
            let mut pieces: Vec<Vec<u8>> = Vec::new();
            let mut rest = text.as_slice();
            while !rest.is_empty() {
                let size = if random.one_in(2) { rest.len() } else { 1 + random.below(rest.len()) };
                let (now, later) = rest.split_at(size);
                pieces.push(now.to_vec());
                rest = later;
            }
            let expected = with_hyper(&pieces).await;
            let found = with_core(&pieces);
            assert_eq!(found, expected, "{} {:?}", text.escape_ascii(), pieces.iter().map(Vec::len).collect::<Vec<_>>());
            requests += expected.len();
            with_body += expected.iter().filter(|seen| !seen.contains("b\"\" None")).count();
            none += usize::from(expected.is_empty());
        }
        println!("server: seed {seed}, {count} connections, {requests} requests, {with_body} of them with a body, {none} connections without any");
    });
}
