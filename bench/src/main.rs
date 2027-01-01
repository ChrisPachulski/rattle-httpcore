//! Times reading heads and chunked bodies: `PROGRAM WHAT ROUNDS`. A round reads 10,000 heads or 100 bodies. It prints the
//! median and the least nanoseconds of a round, and a sum of the lengths that were read, which is the same for every program.

use std::time::Instant;

use rattle_httpcore::HeaderMap;
use rattle_httpcore::Method;
use rattle_httpcore::h1::{Decoded, Decoder, Framing, HeadReader, ReadBuffer};

fn size_of(headers: &HeaderMap) -> usize {
    headers.iter().map(|(name, value)| name.as_str().len() + value.as_bytes().len()).sum()
}

fn once(what: &str, input: &[u8]) -> usize {
    let mut buffer = ReadBuffer::new();
    buffer.extend_from_slice(input);
    match what {
        "small" | "browser" => size_of(&HeadReader::new().request(&mut buffer).unwrap().unwrap().parts.headers),
        "response" => size_of(&HeadReader::new().response(&mut buffer, &Method::GET).unwrap().unwrap().parts.headers),
        _ => {
            let mut body = Decoder::new(Framing::Chunked);
            let mut sum = 0;
            while !body.is_end() {
                if let Decoded::Data(data) = body.decode(&mut buffer, false).unwrap() {
                    sum += data.as_slice().len();
                }
            }
            sum
        }
    }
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
