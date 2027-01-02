<h1 align="center">rattle_httpcore</h1>

<p align="center">
  <em>Bytes in, bytes out. The socket is yours.</em>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/license-MIT-111111?style=flat-square" alt="License: MIT">
  <img src="https://img.shields.io/badge/dependencies-none-111111?style=flat-square" alt="Dependencies: none">
  <img src="https://img.shields.io/badge/message%20framing-proved-111111?style=flat-square" alt="Message framing: proved">
</p>

Much of HTTP isn't I/O. It is knowing where a head ends, how long a body is, and whether the connection may stay open
afterwards.

`rattle_httpcore` is HTTP without I/O for [Rattle](https://github.com/anthropics/rattle) and Rust, with no dependencies.
`rattle_http` (a server) and `rattle_httpc` (a client) are built on it.

## Features

It replaces:

- **The types**: [http](https://github.com/hyperium/http) 1.6.0, with `Request`, `Response`, `HeaderMap`, `Uri`, `Method`,
  `StatusCode`, ...
- **Bodies**: parts of [bytes](https://github.com/tokio-rs/bytes) 1.12.2 (`Bytes`) and of
  [http-body](https://github.com/hyperium/http-body) 1.1 and http-body-util 0.1.5 (`body`).
- **Dates**: [httpdate](https://github.com/pyfisch/httpdate) 1.0.4 (`date`).
- **Messages**: the HTTP/1.1 message handling of [hyper](https://github.com/hyperium/hyper) 1.13.1 and
  [httparse](https://github.com/seanmonstar/httparse) 1.10.1 (`h1`), on byte buffers, for any runtime.

## Quick start

It is for x86-64 Linux, like [Rattle](https://github.com/anthropics/rattle) itself. In `MODULE.bazel`:

```starlark
bazel_dep(name = "rattle_httpcore")
git_override(
    module_name = "rattle_httpcore",
    remote = "https://github.com/ChrisPachulski/rattle-httpcore.git",
    branch = "main",  # or pin it: commit = "..."
)
```

and in `BUILD.bazel`, `"@rattle_httpcore//:rattle_httpcore"` among the `deps`. Bazel reads overrides only from the module that
you build, so yours needs one for `rattle` too, as in this repository's `MODULE.bazel`. Change the path of `rattle` to your
checkout of it, with its compiler built.

A program in plain Rattle that is proved can call all of this: nothing here does any IO by itself. What it can rely on is under
[Proof status](#proof-status). [tests/consumer](tests/consumer/src/lib.rt) is such a program. It proves that a header's value never has a line
break in it, whatever a user typed.

With cargo: `rattle_httpcore = { git = "https://github.com/ChrisPachulski/rattle-httpcore" }`.

```rust
use rattle_httpcore::{Method, Request, header};

let request = Request::post("https://example.com/a?b=c")
    .header(header::CONTENT_TYPE, "text/plain")
    .body("hello")
    .unwrap();
assert_eq!(request.method(), Method::POST);
assert_eq!(request.uri().query(), Some("b=c"));
```

## How it works

Nothing here reads or writes a socket. Whoever does keeps a `ReadBuffer` of what came in and a `Vec<u8>` of what goes out.

```mermaid
%%{init: {"flowchart": {"defaultRenderer": "elk"}} }%%
flowchart TD
    sock[/"bytes that you read"/] --> buf["ReadBuffer"]
    buf --> heads["HeadReader"]
    heads -->|"None: read more"| sock
    heads -->|"RequestHead or ResponseHead"| you["your server or client"]
    heads -->|"its Framing"| dec["Decoder"]
    buf --> dec
    dec -->|"Data, Trailers, End"| you
    you --> enc["encode_response or encode_request"]
    enc -->|"the head"| out(["bytes that you send"])
    enc --> body["Encoder"]
    you -->|"body data"| body
    body --> out
    class sock source
    class buf,heads,dec,enc,body step
    class you choice
    class out output
    classDef source fill:#2a4858,stroke:#00f0ff,color:#e0e0e0
    classDef step fill:#1a1a2a,stroke:#8888cc,color:#c0c0c0
    classDef choice fill:#3a3a1a,stroke:#ffcc00,color:#e0e0e0
    classDef output fill:#1a3a2a,stroke:#00ff88,color:#e0e0e0
```

## Where a body ends

Two readers of one connection that disagree about this can be made to see different requests. These are hyper 1.13.1's decisions, and
`specs/Framing.antt` states them as one function of the header fields:

| A request with | is read as |
|---|---|
| `transfer-encoding` whose last coding is `chunked` | chunked. If there is a `content-length` too, it is dropped from the head, and the connection closes after the response. |
| `transfer-encoding` that ends otherwise, or in HTTP/1.0 | an error |
| lengths that differ, or one that is no number, before any `transfer-encoding` | an error |
| one length, even if it is said twice | that many bytes. The head keeps one of them. |
| neither | no body |

With a response, `transfer-encoding` also wins over a length. If it doesn't end in `chunked`, or if there is neither, the body ends with the
connection.

## Proof status

`bazel build //:rattle_httpcore` proves this library, with no axiom and nothing left out, with Rattle at commit `3237c1496`. All of it has no
undefined behaviour, as far as Rattle's own assumptions hold (see its docs). The `.rt` files also have contracts, in terms of `specs/`:

| | What is proved |
|---|---|
| `RequestFields`, `AnswerFields`, `parse_length`, `is_chunked`, `has_option` | The framing and `keep_alive` are those that `specs/Framing.antt` gives for the list of header fields. |
| `proofs/Agreement.antt`, about that function | A request that ends after n bytes has no `transfer-encoding`, and each `content-length` in it says n. No request's body goes on until the connection closes. HTTP/1.0 is never chunked. |
| `request_head`, `response_head` | The method, target, version, status, reason, fields and what is left are those of `specs/Head.antt`, or the same error, or the same wish for more bytes. A target that isn't UTF-8 is refused too. |
| `Decoder` | Each piece that `decode` gives is the next part of the one reading that `specs/Body.antt` gives of the input, and the buffer is left right after it. At `is_end` it is left right after the body. |
| `cuts`, about that reading | It is the same however the input is cut into pieces. |
| `Encoder`'s chunks, `chunk_is_read_back` | What is written for a chunk, and at the end, is read back as the same data and nothing else. |
| `HeaderName::from_bytes`, `Method::from_bytes` | They take exactly the names made of token bytes, and of a header's at most 65535. A method keeps its text. |
| `HeaderValue::from_bytes`, `from_str`, `from_maybe_shared` | They take exactly the bytes that are allowed, and keep them. |
| `HeaderValue::as_bytes`, `to_str` | They give the value's own bytes. That `to_str` refuses only what it should is tested. |
| `HeaderValue::from_static`, `len`, `is_empty`, `set_sensitive`, `is_sensitive` | A static text becomes a value with just its bytes, `is_empty` is true exactly when `len` is 0, and the mark is the one that was set. |
| `HeaderName::from_lowercase` | What it takes is a name by the rules of a header's name. That it takes each such name is tested. |
| `StatusCode` | `from_u16` takes exactly 100 to 999, and `from_bytes` exactly the three digits of one. `is_success` and its like are true exactly for their hundred. |
| `Method::is_safe`, `is_idempotent` | True exactly for the methods that `specs/Method.antt` lists. |
| `Bytes` | What `to_vec`, `split_to`, `split_off`, `truncate` and `clear` give and leave, as lists of bytes. Not `slice`, and `len` is only proved to be no less than the number of bytes. |
| `Request`, `Response` | `new`, `from_parts`, `into_parts`, `into_body` and the methods that read or lend a part: each is about its own part, and the others stay. Not `map` or the builders. |
| `ReadBuffer` | What is unread after each call, but for `space`, `keep` and `skip_line_breaks`. |

`request_head`, `response_head`, the reading of the framing, and the decoder's step for one byte are also proved never to panic, whatever
comes in.

Not proved:

- `parse.rs`, which joins these parts: that `HeadReader` calls them in this order, puts the fields into the `HeaderMap` and leaves out a
  `content-length` that doesn't count, and that a response to `HEAD` or with 204 has no body.
- That a header's name is kept in lower case, and `HeaderMap`, `Uri`, `date`, `body` and the heads that are written. For these the proof says
  that they have no undefined behaviour, and nothing more.
- The fields that come out of a body's trailers. That their bytes are the right ones is proved.
- That calls end, or that other functions don't panic, such as `HeadReader` and `decode` as a whole.

The tests cover those. Cargo builds `src/plain/`, a copy of the `.rt` files without the contracts, and a test in `oracle/` compares the two. The
program that runs the unit tests under Rattle isn't proved. The rule sets `const_eval`, which the proof needs for a constant.

Of 18 bugs planted in the proved files, such as lengths that may differ, a `\n` that ends a chunk's size, or a blank before the colon, the proof
refused 18.

A `StatusCode`, a `Method` and a `Version` can be compared with `==` in plain Rattle. A proof can use that two equal versions are the same version. The other types can only be compared in Rattle's Rust dialect or through their texts.
Under Rattle a panic in this library prints no message, since the library promises to do no IO.

## Tests

```sh
bazel test //:rattle_httpcore_test   # the unit tests, built by Rattle
cargo test                           # the same, built by rustc
(cd oracle && cargo test --release)  # against the real crates
```

| | Passed |
|---|---|
| Unit tests, Rattle | 36 of 36 |
| Unit tests, rustc | 36 of 36, and 1 doctest |
| Oracle, a server's half | 60,000 connections with up to 3 requests each, a quarter of them damaged, cut at random: the same requests, bodies and trailers as hyper 1.13.1 hands out (29,494 requests) |
| Oracle, a client's half | 40,000 exchanges, as hyper's client sends and reads them |
| Oracle, types | 300,000 URIs, 200,768 names, values and methods each, and 20,000 header maps against http 1.6.0, and 200,000 dates against httpdate 1.0.4 |

Run with Rattle at commit `3237c1496`, Bazel 9.3.1 and rustc 1.96.1. `Bytes` is not compared with bytes. The server's
test compares the requests that come out, and not whether damaged input is refused at once or waited on. [bench/RESULTS.md](bench/RESULTS.md) has
timings.

## Limits

- HTTP/1.1 and HTTP/1.0 only. `h1` recognizes the start of HTTP/2 in order to refuse it.
- `Empty`, `Full`, `Limited` and `Collect` in `body` carry `Bytes`; those of http-body-util are generic over the buffer.
- `BytesMut`, `Buf` and `BufMut` of bytes are not here.
- All the results above are from x86-64 Linux. No other platform is claimed to work.

## Credits

The names, signatures, texts and decisions are those of the crates above, and parts are close to their source. They are by
the http-rs authors, Sean McArthur and the hyper contributors, Carl Lerche, and Pyfisch. Their MIT notices are in `NOTICE`.
The rest is under the MIT License in `LICENSE`.
