<h1 align="center">rattle_httpcore</h1>

<p align="center">
  <em>Bytes in, bytes out. The socket is yours.</em>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/license-MIT-111111?style=flat-square" alt="License: MIT">
  <img src="https://img.shields.io/badge/dependencies-none-111111?style=flat-square" alt="Dependencies: none">
  <img src="https://img.shields.io/badge/Rattle%20build-memory%20safety%20proved-111111?style=flat-square" alt="Rattle build: memory safety proved">
</p>

Much of HTTP isn't I/O. It is knowing where a head ends, how long a body is, and whether the connection may stay open
afterwards.

`rattle_httpcore` is HTTP without I/O for [Rattle](https://github.com/anthropics/rattle) and Rust, with no dependencies.
`rattle_http` (a server) and `rattle_httpc` (a client) are built on it.

## Features

It replaces:

- **The types**: [http](https://github.com/hyperium/http) 1.4.2, with `Request`, `Response`, `HeaderMap`, `Uri`, `Method`,
  `StatusCode`, ...
- **Bodies**: parts of [bytes](https://github.com/tokio-rs/bytes) 1.12 (`Bytes`) and of
  [http-body](https://github.com/hyperium/http-body) 1.1 and http-body-util 0.1.5 (`body`).
- **Dates**: [httpdate](https://github.com/pyfisch/httpdate) 1.0.3 (`date`).
- **Messages**: the HTTP/1.1 message handling of [hyper](https://github.com/hyperium/hyper) 1.10.1 and
  [httparse](https://github.com/seanmonstar/httparse) 1.10.1 (`h1`), on byte buffers, for any runtime.

## Quick start

With Bazel, in your `MODULE.bazel`:

```starlark
bazel_dep(name = "rattle")
local_path_override(module_name = "rattle", path = "/path/to/rattle/rattle")

bazel_dep(name = "rattle_httpcore")
local_path_override(module_name = "rattle_httpcore", path = "../rattle-httpcore")
```

and `"@rattle_httpcore//:rattle_httpcore"` in the `deps` of your crate. `rattle` is the `rattle/` folder of a checkout of
[Rattle](https://github.com/anthropics/rattle) whose compiler is built; to build here, set its path in this repository's
`MODULE.bazel` too.

With cargo (Rust 2024 edition; tested with 1.96): `rattle_httpcore = { path = "../rattle-httpcore" }`.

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

## What was tested

- 36 unit tests, which pass under rustc (`cargo test`, with 1 doctest) and under Rattle
  (`bazel test //:rattle_httpcore_test`).
- 5 tests in `oracle/`, all passing: the types against http 1.4.2, dates against httpdate 1.0.3, and the client half
  of `h1` against hyper 1.10.1. `Bytes` is not compared with bytes. Run them with `cd oracle && cargo test --release`.
  The server half is compared with hyper in the `oracle/` of `rattle-http`.

There is no benchmark.

## Proof status

The Rattle build of this crate and of its tests is proved (`bazel build //:rattle_httpcore` checks it), with Rattle at commit
`3237c149`. For `.rs` files such a proof means memory safety, no undefined behaviour, and nothing more. There are no
contracts here, so nothing is proved about what the functions return, and the code can still panic, run forever or give
wrong answers. Builds by cargo are not covered. The rule sets `const_eval`, which the
proof needs for a constant.

## Limits

- HTTP/1.1 and HTTP/1.0 only. `h1` recognizes the start of HTTP/2 in order to refuse it.
- `Empty`, `Full`, `Limited` and `Collect` in `body` carry `Bytes`; those of http-body-util are generic over the buffer.
- `BytesMut`, `Buf` and `BufMut` of bytes are not here.
- All the results above are from x86-64 Linux. No other platform is claimed to work.

## Credits

The names, signatures, texts and decisions are those of the crates above, and parts are close to their source. They are by
the http-rs authors, Sean McArthur and the hyper contributors, Carl Lerche, and Pyfisch. Their MIT notices are in `NOTICE`.
The rest is under the MIT License in `LICENSE`.
