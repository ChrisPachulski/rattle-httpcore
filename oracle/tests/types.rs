//! The types of rattle_httpcore against those of the `http` and `httpdate` crates, and its
//! client half against hyper's.

use std::time::Duration;

use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
use oracle_httpcore::random::{Random, scaled, seed};
use oracle_httpcore::wait::wait;
use oracle_httpcore::wire::{Step, talk, with_paused_clock};

/// Describes values in words that both halves give in the same way.
macro_rules! describe {
    ($module:ident, $http:ident) => {
        mod $module {
            use std::hash::{DefaultHasher, Hash, Hasher};

            use $http::header::{Entry, HeaderMap, HeaderName, HeaderValue};
            use $http::uri::{Authority, PathAndQuery, Scheme, Uri};
            use $http::{Method, StatusCode, request};

            fn hash<T: Hash>(value: &T) -> u64 {
                let mut hasher = DefaultHasher::new();
                value.hash(&mut hasher);
                hasher.finish()
            }

            pub fn uri(text: &str) -> String {
                let uri = match text.parse::<Uri>() {
                    Ok(uri) => uri,
                    Err(e) => return format!("{e}"),
                };
                let port = uri
                    .port()
                    .map(|port| (port.as_str().to_string(), port.as_u16()));
                let authority = uri
                    .authority()
                    .map(|authority| authority.as_str().to_string());
                let pq = uri.path_and_query().map(|pq| pq.as_str().to_string());
                format!(
                    "{uri} {uri:?} {:?} {authority:?} {:?} {port:?} {:?} {:?} {:?} {pq:?}",
                    uri.scheme_str(),
                    uri.host(),
                    uri.port_u16(),
                    uri.path(),
                    uri.query(),
                )
            }

            /// Whether two of them are the same, however they are written.
            pub fn equal_uris(one: &str, two: &str) -> Option<(bool, bool)> {
                let (one, two) = (one.parse::<Uri>().ok()?, two.parse::<Uri>().ok()?);
                assert!(one != two || hash(&one) == hash(&two));
                Some((one == two, one.authority() == two.authority()))
            }

            pub fn uri_parts(scheme: &str, authority: &str, path: &str) -> String {
                let show = |result: Result<String, String>| match result {
                    Ok(text) => text,
                    Err(text) => format!("error {text}"),
                };
                let one = Scheme::try_from(scheme).map(|v| format!("{v} {v:?}"));
                let two = Authority::try_from(authority)
                    .map(|v| format!("{v} {:?} {:?}", v.host(), v.port_u16()));
                let three = PathAndQuery::try_from(path)
                    .map(|v| format!("{v} {:?} {:?}", v.path(), v.query()));
                let built = Uri::builder()
                    .scheme(scheme)
                    .authority(authority)
                    .path_and_query(path);
                let without_scheme = Uri::builder().authority(authority).path_and_query(path);
                [
                    show(one.map_err(|e| e.to_string())),
                    show(two.map_err(|e| e.to_string())),
                    show(three.map_err(|e| e.to_string())),
                    show(
                        built
                            .build()
                            .map(|v| v.to_string())
                            .map_err(|e| e.to_string()),
                    ),
                    show(
                        without_scheme
                            .build()
                            .map(|v| v.to_string())
                            .map_err(|e| e.to_string()),
                    ),
                ]
                .join(" | ")
            }

            pub fn name(bytes: &[u8]) -> String {
                // `http` takes a quote here, which isn't valid in a name, and refuses it elsewhere.
                let lower = HeaderName::from_lowercase(bytes).is_ok() && !bytes.contains(&b'"');
                match HeaderName::from_bytes(bytes) {
                    Ok(name) => format!("{name} {name:?} {lower}"),
                    Err(e) => format!("{e} {lower}"),
                }
            }

            pub fn value(bytes: &[u8]) -> String {
                let text = std::str::from_utf8(bytes).ok();
                let from_text = text.map(|text| HeaderValue::from_str(text).is_ok());
                match HeaderValue::from_bytes(bytes) {
                    Ok(value) => {
                        let text = value
                            .to_str()
                            .map(str::to_string)
                            .map_err(|e| e.to_string());
                        format!("{value:?} {text:?} {} {from_text:?}", value.len())
                    }
                    Err(e) => format!("{e} {from_text:?}"),
                }
            }

            pub fn method(bytes: &[u8]) -> String {
                match Method::from_bytes(bytes) {
                    Ok(m) => format!("{m} {m:?} {} {}", m.is_safe(), m.is_idempotent()),
                    Err(e) => e.to_string(),
                }
            }

            pub fn status(code: u16, text: &[u8]) -> String {
                let from_text = StatusCode::from_bytes(text).map(|code| code.as_u16());
                let from_text = from_text.map_err(|e| e.to_string());
                match StatusCode::from_u16(code) {
                    Ok(s) => format!(
                        "{s} {s:?} {} {:?} {} {} {} {} {} {from_text:?}",
                        s.as_str(),
                        s.canonical_reason(),
                        s.is_informational(),
                        s.is_success(),
                        s.is_redirection(),
                        s.is_client_error(),
                        s.is_server_error(),
                    ),
                    Err(e) => format!("{e} {from_text:?}"),
                }
            }

            /// What each change of a map gives, and the map after it.
            pub fn map(changes: &[(u8, &str, &str)]) -> Vec<String> {
                let mut map = HeaderMap::new();
                let mut out = Vec::new();
                for (kind, name, text) in changes {
                    let key = HeaderName::from_bytes(name.as_bytes()).unwrap();
                    let new = HeaderValue::from_str(text).unwrap();
                    let gave = match kind {
                        0 | 1 => format!("{:?}", map.append(key, new)),
                        2 => format!("{:?}", map.insert(key, new)),
                        3 => format!("{:?}", map.remove(*name)),
                        4 => format!("{:?}", map.entry(key).or_insert(new)),
                        5 => match map.entry(key) {
                            Entry::Occupied(mut entry) => {
                                entry.append(new);
                                format!("{:?}", entry.iter().collect::<Vec<_>>())
                            }
                            Entry::Vacant(entry) => format!("{:?}", entry.insert(new)),
                        },
                        6 => {
                            let more: HeaderMap = [(key, new)].into_iter().collect();
                            map.extend(more);
                            String::new()
                        }
                        7 => format!("{:?}", map.get(*name)),
                        8 => format!("{:?}", map.get_all(*name).iter().collect::<Vec<_>>()),
                        _ => {
                            for value in map.values_mut() {
                                value.set_sensitive(true);
                            }
                            format!("{:?}", map.contains_key(*name))
                        }
                    };
                    let all: Vec<(&HeaderName, &HeaderValue)> = map.iter().collect();
                    let keys: Vec<&HeaderName> = map.keys().collect();
                    let sizes = (map.len(), map.keys_len(), map.is_empty());
                    let owned: Vec<(Option<HeaderName>, HeaderValue)> =
                        map.clone().into_iter().collect();
                    out.push(format!(
                        "{gave} {all:?} {keys:?} {sizes:?} {map:?} {owned:?}"
                    ));
                }
                out
            }

            pub fn request(method: &str, uri: &str, headers: &[(&str, &str)]) -> request::Parts {
                let mut request = $http::Request::builder().method(method).uri(uri);
                for (name, value) in headers {
                    request = request.header(*name, *value);
                }
                request.body(()).unwrap().into_parts().0
            }
        }
    };
}

describe!(real, http);
describe!(port, rattle_httpcore);

#[test]
fn uris() {
    const PIECES: [&str; 42] = [
        "http",
        "https",
        "ftp",
        "://",
        ":",
        "/",
        "/",
        "//",
        "?",
        "?",
        "#",
        "@",
        "a",
        "b.c",
        "example.com",
        "EXAMPLE.com",
        "80",
        ":80",
        ":443",
        ":99999",
        ":0",
        "[::1]",
        "[",
        "]",
        "%20",
        "%",
        "%zz",
        " ",
        "é",
        "\"",
        "{x}",
        "<",
        "|",
        "^",
        "*",
        "u:p@",
        "&",
        "=",
        "+",
        ".",
        "\u{7f}",
        "\\",
    ];
    let seed = seed(1);
    let mut random = Random::new(seed);
    let count = scaled(300_000);
    let mut good: Vec<String> = Vec::new();
    for _ in 0..count {
        let text = random.text(&PIECES, 7);
        let expected = real::uri(&text);
        assert_eq!(port::uri(&text), expected, "{text:?}");
        if text.parse::<http::Uri>().is_ok() {
            good.push(text);
        }
    }
    for size in [65_534, 65_535, 65_536] {
        let text = format!("/{}", "x".repeat(size - 1));
        assert_eq!(port::uri(&text), real::uri(&text), "{size}");
    }
    for _ in 0..count {
        let (one, two) = (random.below(good.len()), random.below(good.len()));
        let (one, two) = (good[one].clone(), good[two].clone());
        let two = if random.one_in(2) {
            one.to_uppercase()
        } else {
            two
        };
        assert_eq!(
            port::equal_uris(&one, &two),
            real::equal_uris(&one, &two),
            "{one} {two}"
        );
    }
    for _ in 0..count {
        let texts = [1, 3, 4].map(|most| random.text(&PIECES, most));
        let [scheme, authority, path] = &texts;
        let expected = real::uri_parts(scheme, authority, path);
        assert_eq!(
            port::uri_parts(scheme, authority, path),
            expected,
            "{texts:?}"
        );
    }
    println!(
        "URIs: seed {seed}, {count} texts ({} valid), {count} pairs, {count} from parts",
        good.len()
    );
}

#[test]
fn names_values_methods_and_statuses() {
    let seed = seed(2);
    let mut random = Random::new(seed);
    for b in 0..=255u8 {
        for bytes in [vec![b], vec![b'a', b], vec![b, b'Z', b]] {
            assert_eq!(port::name(&bytes), real::name(&bytes), "{bytes:?}");
            assert_eq!(port::value(&bytes), real::value(&bytes), "{bytes:?}");
            assert_eq!(port::method(&bytes), real::method(&bytes), "{bytes:?}");
        }
    }
    let count = scaled(200_000);
    for _ in 0..count {
        let len = random.below(24);
        let bytes: Vec<u8> = if random.one_in(4) {
            random.bytes(len)
        } else {
            (0..len)
                .map(|_| random.pick(b"abcXYZ019-_.!~ \"\t(\xc3"))
                .collect()
        };
        assert_eq!(port::name(&bytes), real::name(&bytes), "{bytes:?}");
        assert_eq!(port::value(&bytes), real::value(&bytes), "{bytes:?}");
        assert_eq!(port::method(&bytes), real::method(&bytes), "{bytes:?}");
    }
    for size in [65_534, 65_535, 65_536, 70_000] {
        let bytes = vec![b'a'; size];
        assert_eq!(port::name(&bytes), real::name(&bytes), "{size}");
    }
    for known in [
        "GET", "HEAD", "POST", "PUT", "DELETE", "OPTIONS", "TRACE", "PATCH", "CONNECT",
    ] {
        assert_eq!(
            port::method(known.as_bytes()),
            real::method(known.as_bytes())
        );
    }
    for code in 0..=1100u16 {
        for text in [code.to_string(), format!("{code:03}"), format!("+{code}")] {
            let text = text.as_bytes();
            assert_eq!(port::status(code, text), real::status(code, text), "{code}");
        }
    }
    println!(
        "names, values, methods: seed {seed}, {} each; 1101 statuses",
        768 + count
    );
}

#[test]
fn header_maps() {
    const NAMES: [&str; 8] = [
        "host",
        "Host",
        "accept",
        "x-a",
        "X-A",
        "x-b",
        "content-length",
        "set-cookie",
    ];
    let seed = seed(3);
    let mut random = Random::new(seed);
    let count = scaled(20_000);
    let mut total = 0;
    for _ in 0..count {
        let changes: Vec<(u8, &str, &str)> = (0..random.below(25))
            .map(|_| {
                (
                    random.below(10) as u8,
                    random.pick(&NAMES),
                    random.pick(&["1", "2", "3"]),
                )
            })
            .collect();
        total += changes.len();
        assert_eq!(port::map(&changes), real::map(&changes), "{changes:?}");
    }
    println!("header maps: seed {seed}, {count} maps, {total} changes");
}

#[test]
fn dates() {
    use std::time::UNIX_EPOCH;
    let seed = seed(4);
    let mut random = Random::new(seed);
    let count = scaled(200_000);
    let mut parsed = 0;
    for i in 0..count as u64 {
        // Around every day of the first centuries, and then anywhere up to the year 9999.
        let seconds = if i < 100_000 {
            i * 86_400 - (i > 0) as u64
        } else {
            random.next() % 253_402_300_800
        };
        let time = UNIX_EPOCH + Duration::from_secs(seconds);
        let text = httpdate::fmt_http_date(time);
        assert_eq!(rattle_httpcore::date::fmt_http_date(time), text);
        let mut bytes = text.into_bytes();
        if random.one_in(2) {
            random.damage(&mut bytes, b"0123456789 ,:-GMTSunJanFeb");
        }
        let text = String::from_utf8(bytes).unwrap();
        let expected = httpdate::parse_http_date(&text).ok();
        assert_eq!(
            rattle_httpcore::date::parse_http_date(&text),
            expected,
            "{text}"
        );
        parsed += usize::from(expected.is_some());
    }
    for text in [
        "Sunday, 06-Nov-94 08:49:37 GMT",
        "Sun Nov  6 08:49:37 1994",
        "Sun Nov 16 08:49:37 1994",
        "Sunday, 06-Nov-69 08:49:37 GMT",
        "Sunday, 06-Nov-70 08:49:37 GMT",
        "Thu, 29 Feb 2023 00:00:00 GMT",
        "Thu, 29 Feb 2024 23:59:60 GMT",
        "",
    ] {
        let expected = httpdate::parse_http_date(text).ok();
        assert_eq!(rattle_httpcore::date::parse_http_date(text), expected, "{text}");
    }
    println!("dates: seed {seed}, {count} formatted and parsed, {parsed} of them valid");
}

/// How the client of these tests sends a request.
#[derive(Clone, Copy, Debug)]
enum Content {
    None,
    Known(&'static str),
    Chunks(&'static [&'static str]),
}

/// What hyper's client sends, and what it makes of `answer`.
async fn with_hyper(
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    content: Content,
    answer: &[u8],
) -> (String, String) {
    use http_body_util::{Either, Empty, Full, StreamBody};
    use hyper::body::Frame;
    type Error = std::convert::Infallible;
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let steps = [
        Step::Wait(1),
        Step::Send(answer.to_vec()),
        Step::Wait(1),
        Step::End,
    ];
    let server =
        tokio::spawn(async move { talk(theirs, &steps, Duration::from_millis(50)).await.text });
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(ours))
        .await
        .unwrap();
    let running = tokio::spawn(async move {
        let _ = connection.await;
    });
    let body = match content {
        Content::None => Either::Left(Either::Left(Empty::<bytes::Bytes>::new())),
        Content::Known(text) => Either::Left(Either::Right(Full::new(bytes::Bytes::from(text)))),
        Content::Chunks(chunks) => {
            let mut frames: Vec<Result<Frame<bytes::Bytes>, Error>> = Vec::new();
            for text in chunks {
                frames.push(Ok(Frame::data(bytes::Bytes::from(*text))));
            }
            Either::Right(StreamBody::new(futures_util::stream::iter(frames)))
        }
    };
    let parts = real::request(method, uri, headers);
    let response = sender
        .send_request(http::Request::from_parts(parts, body))
        .await;
    let seen = match response {
        Ok(response) => {
            let (head, body) = response.into_parts();
            let body = match body.collect().await {
                Ok(all) => {
                    let trailers = format!("{:?}", all.trailers());
                    format!("{:?} {trailers}", all.to_bytes())
                }
                Err(_) => "broken".to_string(),
            };
            format!(
                "{:?} {} {:?} {body}",
                head.version, head.status, head.headers
            )
        }
        Err(_) => "no response".to_string(),
    };
    drop(sender);
    let sent = server.await.unwrap();
    running.abort();
    (sent, seen)
}

/// The same with rattle_httpcore, on buffers alone.
fn with_core(
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    content: Content,
    answer: &[u8],
) -> (String, String) {
    use rattle_httpcore::h1::{BodySize, Decoded, Decoder, HeadReader, ReadBuffer, encode_request};
    let mut parts = port::request(method, uri, headers);
    let method = parts.method.clone();
    let mut out: Vec<u8> = Vec::new();
    let size = match content {
        Content::None => BodySize::Empty,
        // hyper asks the body whether it is at its end already.
        Content::Known("") => BodySize::Empty,
        Content::Known(text) => BodySize::Known(text.len() as u64),
        Content::Chunks(_) => BodySize::Unknown,
    };
    let mut encoder = encode_request(&mut parts, size, &mut out);
    let pieces: &[&str] = match &content {
        Content::None => &[],
        Content::Known(text) => std::slice::from_ref(text),
        Content::Chunks(chunks) => chunks,
    };
    for piece in pieces {
        if !encoder.is_end() && !piece.is_empty() {
            encoder.encode(piece.as_bytes(), &mut out);
        }
    }
    if encoder.end(&mut out).is_err() && matches!(content, Content::Chunks(_)) {
        // Less than was announced, which hyper notices before it sends anything. If the body says
        // that its first piece is the last one, it sends that.
        return (String::new(), "no response".to_string());
    }
    let sent = out.escape_ascii().to_string();

    let mut input = ReadBuffer::new();
    input.extend_from_slice(answer);
    let head = match HeadReader::new().response(&mut input, &method) {
        Ok(Some(head)) => head,
        _ => return (sent, "no response".to_string()),
    };
    let mut decoder = Decoder::new(head.framing);
    let mut data: Vec<u8> = Vec::new();
    let mut trailers = None;
    let mut is_broken = false;
    while !decoder.is_end() {
        match decoder.decode(&mut input, true) {
            Ok(Decoded::Data(more)) => data.extend_from_slice(more.as_slice()),
            Ok(Decoded::Trailers(more)) => trailers = Some(more),
            Ok(Decoded::End) => break,
            Ok(Decoded::NeedsMore) | Err(_) => {
                is_broken = true;
                break;
            }
        }
    }
    let body = if is_broken {
        "broken".to_string()
    } else {
        format!("{:?} {trailers:?}", bytes::Bytes::from(data))
    };
    let parts = head.parts;
    (
        sent,
        format!(
            "{:?} {} {:?} {body}",
            parts.version, parts.status, parts.headers
        ),
    )
}

#[test]
fn requests_and_responses_of_a_client() {
    const STATUS_LINES: [&str; 14] = [
        "HTTP/1.1 200 OK",
        "HTTP/1.1 200 OK",
        "HTTP/1.0 200 OK",
        "HTTP/1.1 200",
        "HTTP/1.1 200 ",
        "HTTP/1.1 204 No Content",
        "HTTP/1.1 304 Not Modified",
        "HTTP/1.1 404 é",
        "HTTP/1.1 99 x",
        "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 201 Created",
        "HTTP/1.1 999 x",
        "HTTP/2.0 200 OK",
        "HTTP/1.1  200 OK",
        "HTTP/1.1 101 Switching Protocols",
    ];
    const LINES: [&str; 14] = [
        "content-length: 5",
        "content-length: 5",
        "content-length: 9",
        "content-length: x",
        "transfer-encoding: chunked",
        "transfer-encoding: chunked",
        "transfer-encoding: gzip",
        "transfer-encoding: gzip, chunked",
        "connection: close",
        "A: b",
        "x-a : b",
        "x: é",
        "content-length: 0",
        " folded",
    ];
    const BODIES: [&str; 8] = [
        "hello",
        "",
        "5\r\nhello\r\n0\r\n\r\n",
        "2;x\r\nab\r\n1\r\nc\r\n0\r\nx-t: 1\r\n\r\n",
        "5\r\nhell",
        "5\r\nhello\r\n",
        "x\r\n",
        "hello there",
    ];
    const HEADERS: [(&str, &str); 9] = [
        ("host", "h"),
        ("content-length", "3"),
        ("content-length", "4"),
        ("X-Long-Name", "v"),
        ("transfer-encoding", "chunked"),
        ("transfer-encoding", "gzip"),
        ("connection", "close"),
        ("expect", "100-continue"),
        ("trailer", "x"),
    ];
    with_paused_clock(async {
        let seed = seed(5);
        let mut random = Random::new(seed);
        let count = scaled(40_000);
        let mut kinds = [0usize; 3];
        for _ in 0..count {
            let method = random.pick(&[
                "GET", "GET", "HEAD", "POST", "POST", "PUT", "CONNECT", "BREW",
            ]);
            let uri = if method == "CONNECT" {
                "h:80"
            } else {
                random.pick(&["/", "/a?b=c", "*"])
            };
            let mut headers: Vec<(&str, &str)> = Vec::new();
            for _ in 0..random.below(3) {
                headers.push(random.pick(&HEADERS));
            }
            let content = random.pick(&[
                Content::None,
                Content::Known("abc"),
                Content::Known(""),
                Content::Chunks(&["ab", "", "c"]),
                Content::Chunks(&[]),
            ]);
            let mut answer = String::from(random.pick(&STATUS_LINES));
            answer.push_str("\r\n");
            for _ in 0..random.below(3) {
                answer.push_str(random.pick(&LINES));
                answer.push_str("\r\n");
            }
            answer.push_str("\r\n");
            answer.push_str(random.pick(&BODIES));
            let mut answer = answer.into_bytes();
            if random.one_in(3) {
                random.damage(&mut answer, b"\r\n :;0129aHT/.\0\xff");
            }
            let expected = with_hyper(method, uri, &headers, content, &answer).await;
            let found = with_core(method, uri, &headers, content, &answer);
            let shown = answer.escape_ascii();
            assert_eq!(
                found, expected,
                "{method} {uri} {headers:?} {content:?} {shown}"
            );
            kinds[if expected.1 == "no response" {
                0
            } else if expected.1.ends_with("broken") {
                1
            } else {
                2
            }] += 1;
            wait(1).await;
        }
        let [none, broken, whole] = kinds;
        println!(
            "client: seed {seed}, {count} exchanges: {whole} whole, {broken} broken off, {none} \
             refused"
        );
    });
}
